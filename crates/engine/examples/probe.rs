//! Run the engine alone (no UI) for debugging: `MACWIN_DEBUG_KEYS=1 cargo run -p macwin-engine --example probe`
fn main() {
    let (_engine, warnings) = macwin_engine::Engine::start(
        macwin_engine::Config::default(),
        Box::new(|ev| eprintln!("event: {ev:?}")),
    )
    .expect("engine");
    eprintln!("engine started, warnings={warnings:?}");
    std::thread::sleep(std::time::Duration::from_secs(u64::MAX / 4));
}
