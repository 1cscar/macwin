//! Media Foundation sink writer: BGRA D3D11 textures + PCM → MP4 (H.264/HEVC/AV1 + AAC).
//!
//! GPU path: textures go to the encoder through an `IMFDXGIDeviceManager`, so
//! colour conversion and encoding stay on the GPU (hardware MFT). If the driver
//! refuses that, the CPU path reads frames back and lets MF pick any encoder.

use crate::EncoderPreset;
use std::path::Path;
use windows::core::{Interface, HSTRING};
use windows::Win32::Graphics::Direct3D11::{
    ID3D11Device, ID3D11DeviceContext, ID3D11Texture2D, D3D11_CPU_ACCESS_READ, D3D11_MAPPED_SUBRESOURCE,
    D3D11_MAP_READ, D3D11_TEXTURE2D_DESC, D3D11_USAGE_STAGING,
};
use windows::Win32::Media::MediaFoundation::*;

pub struct Writer {
    sink: IMFSinkWriter,
    video: u32,
    audio: Option<u32>,
    gpu: bool,
    width: u32,
    height: u32,
    frame_100ns: i64,
    // kept alive for the GPU path
    _manager: Option<IMFDXGIDeviceManager>,
}

fn attr_u64(hi: u32, lo: u32) -> u64 {
    ((hi as u64) << 32) | lo as u64
}

fn video_type(subtype: &windows::core::GUID, w: u32, h: u32, fps: u32) -> windows::core::Result<IMFMediaType> {
    unsafe {
        let t = MFCreateMediaType()?;
        t.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
        t.SetGUID(&MF_MT_SUBTYPE, subtype)?;
        t.SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32)?;
        t.SetUINT64(&MF_MT_FRAME_SIZE, attr_u64(w, h))?;
        t.SetUINT64(&MF_MT_FRAME_RATE, attr_u64(fps, 1))?;
        t.SetUINT64(&MF_MT_PIXEL_ASPECT_RATIO, attr_u64(1, 1))?;
        Ok(t)
    }
}

impl Writer {
    pub fn open(
        path: &Path,
        device: &ID3D11Device,
        w: u32,
        h: u32,
        fps: u32,
        preset: EncoderPreset,
        audio: bool,
    ) -> Result<Writer, String> {
        let mut last = String::new();
        // Preferred codec on GPU, then H.264 on GPU, then H.264 on CPU.
        let mut tries = vec![(preset, true)];
        if preset != EncoderPreset::H264 {
            tries.push((EncoderPreset::H264, true));
        }
        tries.push((EncoderPreset::H264, false));
        for (codec, gpu) in tries {
            let _ = std::fs::remove_file(path);
            match unsafe { Self::try_open(path, device, w, h, fps, codec, gpu, audio) } {
                Ok(wr) => return Ok(wr),
                Err(e) => last = format!("{codec:?}/{}: {e}", if gpu { "GPU" } else { "CPU" }),
            }
        }
        Err(format!("無法建立編碼器（{last}）"))
    }

    #[allow(clippy::too_many_arguments)]
    unsafe fn try_open(
        path: &Path,
        device: &ID3D11Device,
        w: u32,
        h: u32,
        fps: u32,
        codec: EncoderPreset,
        gpu: bool,
        audio: bool,
    ) -> windows::core::Result<Writer> {
        let mut attrs: Option<IMFAttributes> = None;
        MFCreateAttributes(&mut attrs, 4)?;
        let attrs = attrs.unwrap();
        attrs.SetUINT32(&MF_READWRITE_ENABLE_HARDWARE_TRANSFORMS, 1)?;
        attrs.SetGUID(&MF_TRANSCODE_CONTAINERTYPE, &MFTranscodeContainerType_MPEG4)?;
        let mut manager = None;
        if gpu {
            let mut token = 0u32;
            let mut mgr: Option<IMFDXGIDeviceManager> = None;
            MFCreateDXGIDeviceManager(&mut token, &mut mgr)?;
            let mgr = mgr.unwrap();
            mgr.ResetDevice(device, token)?;
            attrs.SetUnknown(&MF_SINK_WRITER_D3D_MANAGER, &mgr)?;
            manager = Some(mgr);
        }
        let sink = MFCreateSinkWriterFromURL(&HSTRING::from(path.as_os_str()), None, &attrs)?;

        let subtype = match codec {
            EncoderPreset::H264 => MFVideoFormat_H264,
            EncoderPreset::Hevc => MFVideoFormat_HEVC,
            EncoderPreset::Av1 => MFVideoFormat_AV1,
        };
        let out = video_type(&subtype, w, h, fps)?;
        let bitrate = ((w as f64 * h as f64 * fps as f64 * 0.12) as u32).clamp(2_000_000, 40_000_000);
        out.SetUINT32(&MF_MT_AVG_BITRATE, bitrate)?;
        if codec == EncoderPreset::H264 {
            out.SetUINT32(&MF_MT_MPEG2_PROFILE, eAVEncH264VProfile_High.0 as u32)?;
        }
        let video = sink.AddStream(&out)?;
        let input = video_type(&MFVideoFormat_RGB32, w, h, fps)?;
        if !gpu {
            // Positive stride = top-down rows.
            input.SetUINT32(&MF_MT_DEFAULT_STRIDE, w * 4)?;
        }
        sink.SetInputMediaType(video, &input, None)?;

        let audio = if audio {
            let a = MFCreateMediaType()?;
            a.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio)?;
            a.SetGUID(&MF_MT_SUBTYPE, &MFAudioFormat_AAC)?;
            a.SetUINT32(&MF_MT_AUDIO_BITS_PER_SAMPLE, 16)?;
            a.SetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND, crate::audio::RATE)?;
            a.SetUINT32(&MF_MT_AUDIO_NUM_CHANNELS, 2)?;
            a.SetUINT32(&MF_MT_AUDIO_AVG_BYTES_PER_SECOND, 24_000)?;
            let idx = sink.AddStream(&a)?;
            let p = MFCreateMediaType()?;
            p.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio)?;
            p.SetGUID(&MF_MT_SUBTYPE, &MFAudioFormat_PCM)?;
            p.SetUINT32(&MF_MT_AUDIO_BITS_PER_SAMPLE, 16)?;
            p.SetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND, crate::audio::RATE)?;
            p.SetUINT32(&MF_MT_AUDIO_NUM_CHANNELS, 2)?;
            p.SetUINT32(&MF_MT_AUDIO_BLOCK_ALIGNMENT, 4)?;
            p.SetUINT32(&MF_MT_AUDIO_AVG_BYTES_PER_SECOND, crate::audio::RATE * 4)?;
            sink.SetInputMediaType(idx, &p, None)?;
            Some(idx)
        } else {
            None
        };
        sink.BeginWriting()?;
        Ok(Writer { sink, video, audio, gpu, width: w, height: h, frame_100ns: 10_000_000 / fps as i64, _manager: manager })
    }

    pub fn is_gpu(&self) -> bool {
        self.gpu
    }

    /// Write one frame. `tex` must be exactly width×height BGRA and must not be
    /// modified afterwards (the encoder may read it later on the GPU path).
    pub fn video(
        &self,
        device: &ID3D11Device,
        ctx: &ID3D11DeviceContext,
        tex: &ID3D11Texture2D,
        t_100ns: i64,
    ) -> windows::core::Result<()> {
        unsafe {
            let buffer = if self.gpu {
                let b = MFCreateDXGISurfaceBuffer(&ID3D11Texture2D::IID, tex, 0, false)?;
                let len = b.cast::<IMF2DBuffer>()?.GetContiguousLength()?;
                b.SetCurrentLength(len)?;
                b
            } else {
                let mut desc = D3D11_TEXTURE2D_DESC::default();
                tex.GetDesc(&mut desc);
                desc.Usage = D3D11_USAGE_STAGING;
                desc.BindFlags = 0;
                desc.CPUAccessFlags = D3D11_CPU_ACCESS_READ.0 as u32;
                desc.MiscFlags = 0;
                let mut staging = None;
                device.CreateTexture2D(&desc, None, Some(&mut staging))?;
                let staging = staging.unwrap();
                ctx.CopyResource(&staging, tex);
                let mut map = D3D11_MAPPED_SUBRESOURCE::default();
                ctx.Map(&staging, 0, D3D11_MAP_READ, 0, Some(&mut map))?;
                let row = self.width as usize * 4;
                let len = row * self.height as usize;
                let b = MFCreateMemoryBuffer(len as u32)?;
                let mut dst = std::ptr::null_mut();
                b.Lock(&mut dst, None, None)?;
                for y in 0..self.height as usize {
                    std::ptr::copy_nonoverlapping(
                        (map.pData as *const u8).add(y * map.RowPitch as usize),
                        dst.add(y * row),
                        row,
                    );
                }
                b.Unlock()?;
                ctx.Unmap(&staging, 0);
                b.SetCurrentLength(len as u32)?;
                b
            };
            let s = MFCreateSample()?;
            s.AddBuffer(&buffer)?;
            s.SetSampleTime(t_100ns)?;
            s.SetSampleDuration(self.frame_100ns)?;
            self.sink.WriteSample(self.video, &s)
        }
    }

    /// Write interleaved stereo f32 samples starting at `t_100ns`.
    pub fn audio(&self, samples: &[f32], t_100ns: i64) -> windows::core::Result<()> {
        let Some(stream) = self.audio else { return Ok(()) };
        if samples.is_empty() {
            return Ok(());
        }
        unsafe {
            let len = samples.len() * 2;
            let b = MFCreateMemoryBuffer(len as u32)?;
            let mut dst = std::ptr::null_mut();
            b.Lock(&mut dst, None, None)?;
            let out = std::slice::from_raw_parts_mut(dst as *mut i16, samples.len());
            for (o, s) in out.iter_mut().zip(samples) {
                *o = (s.clamp(-1.0, 1.0) * 32767.0) as i16;
            }
            b.Unlock()?;
            b.SetCurrentLength(len as u32)?;
            let s = MFCreateSample()?;
            s.AddBuffer(&b)?;
            s.SetSampleTime(t_100ns)?;
            s.SetSampleDuration((samples.len() / 2) as i64 * 10_000_000 / crate::audio::RATE as i64)?;
            self.sink.WriteSample(stream, &s)
        }
    }

    pub fn finish(self) -> windows::core::Result<()> {
        unsafe { self.sink.Finalize() }
    }
}
