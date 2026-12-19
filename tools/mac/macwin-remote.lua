-- 只有瀏覽器最前面的分頁是這些網址，或從這些網址加到 Dock 的 App 在最前面時才作用
-- （其他網頁、其他 App 都照 Mac 原本的方式）。
-- 填 TailRemote 的網址，可以放好幾個，用逗號分開。
local LINKS = {
  "https://my-pc.example.ts.net",
}

-- MacWin 遠端鍵盤：在 Mac 的瀏覽器操作 TailRemote 時，把 ⌘ 快捷鍵交給遠端的 Windows。
--
-- 使用方式：安裝 Hammerspoon 1.x（不是 Hammerspoon 2，那版只用 JavaScript）→ 選單列圖示 → Open Config → 貼上整份內容 → 存檔 → Reload Config
-- 暫停／恢復：⌃⌥⌘M，或點選單列的圖示。
--
-- How: macOS acts on ⌘⇧4, ⌘Tab… when it sees the key with the ⌘ flag. We remove that
-- flag, so the key goes on to the browser. The ⌘ key itself is not touched: TailRemote
-- reports it separately, so Windows still gets ⌘ held down plus the key.

-- How to ask each browser for the address of the tab in front. (Firefox cannot tell.)
local CHROMIUM = "URL of active tab of front window"
local SAFARI = "URL of current tab of front window"
local BROWSERS = {
  ["com.google.Chrome"] = CHROMIUM,
  ["com.google.Chrome.beta"] = CHROMIUM,
  ["com.microsoft.edgemac"] = CHROMIUM,
  ["com.brave.Browser"] = CHROMIUM,
  ["company.thebrowser.Browser"] = CHROMIUM, -- Arc
  ["com.apple.Safari"] = SAFARI,
  ["com.apple.SafariTechnologyPreview"] = SAFARI,
}

-- Web apps: Safari's "Add to Dock" and the ones Chrome / Edge / Brave install.
local WEB_APPS = {
  "com.apple.Safari.WebApp",
  "com.google.Chrome.app.",
  "com.microsoft.edgemac.app.",
  "com.brave.Browser.app.",
}

local M = { webApps = {}, paused = false, remote = false, held = {}, seen = {} }
MacWinRemote = M -- a global, or Lua would garbage-collect the tap

local types = hs.eventtap.event.types
local keys = hs.keycodes.map
local TAB_SETTING = "macwin.keepCmdTab"

-- ⌘C ⌘X ⌘V stay whole: TailRemote syncs the clipboards when it sees them.
local CLIPBOARD = { [keys.c] = true, [keys.x] = true, [keys.v] = true }

local function isRemoteLink(url)
  url = url:lower()
  for _, link in ipairs(LINKS) do
    local base = link:lower():gsub("/+$", "")
    -- The whole host and port must match, not just the beginning of them.
    if url == base or url:sub(1, #base + 1) == base .. "/" then return true end
  end
  return false
end

--- Address of the tab in front, or nil.
local function frontUrl(id)
  local ok, url, err = hs.osascript.applescript(
    ('with timeout of 1 second\ntell application id "%s" to get %s\nend timeout'):format(id, BROWSERS[id]))
  if ok and type(url) == "string" then return url end
  local code = type(err) == "table" and err.NSAppleScriptErrorNumber
  if code == -1743 and not M.warned then
    M.warned = true
    hs.alert.show("請到「系統設定 → 隱私權與安全性 → 自動化」允許 Hammerspoon 控制瀏覽器", 6)
  end
  return nil
end

local function isWebApp(id)
  for _, prefix in ipairs(WEB_APPS) do
    if id:sub(1, #prefix) == prefix then return true end
  end
  return false
end

--- Is one of the links written anywhere in this property list?
local function mentionsLink(value, depth)
  if type(value) == "string" then return isRemoteLink(value) end
  if type(value) ~= "table" or depth > 5 then return false end
  for _, v in pairs(value) do
    if mentionsLink(v, depth + 1) then return true end
  end
  return false
end

--- A web app cannot be asked for its address, but its Info.plist has the one it was
--- made from. Should that be missing, an app named TailRemote is taken for one.
local function isRemoteWebApp(app, id)
  if M.webApps[id] == nil then
    local info = app:path() and hs.application.infoForBundlePath(app:path())
    M.webApps[id] = mentionsLink(info, 0) or (app:name() or ""):find("TailRemote", 1, true) ~= nil
  end
  return M.webApps[id]
end

local function remoteInFront()
  local app = hs.application.frontmostApplication()
  local id = app and app:bundleID()
  if not id then return false end
  if isWebApp(id) then return isRemoteWebApp(app, id) end
  if not BROWSERS[id] then return false end
  local win = app:focusedWindow()
  if not win then return false end
  -- Asking for the address is slow: do it when the tab changed, else every 2 seconds.
  local seen, title, now = M.seen, win:title(), hs.timer.secondsSinceEpoch()
  if seen.id ~= id or seen.win ~= win:id() or seen.title ~= title or now - seen.time > 2 then
    local url = frontUrl(id)
    M.seen = { id = id, win = win:id(), title = title, time = now, remote = url ~= nil and isRemoteLink(url) }
  end
  return M.seen.remote
end

--- Should this ⌘ combination go to Windows?
local function forWindows(code, flags)
  if not flags.cmd then return false end
  if code == keys.m and flags.alt and flags.ctrl then return false end -- pause key
  if code == keys.tab and hs.settings.get(TAB_SETTING) then return false end
  if CLIPBOARD[code] and not (flags.shift or flags.alt or flags.ctrl) then return false end
  return true
end

M.tap = hs.eventtap.new({ types.keyDown, types.keyUp }, function(event)
  local code, flags = event:getKeyCode(), event:getFlags()
  if event:getType() == types.keyDown then
    if not forWindows(code, flags) then return false end
    M.held[code] = true
  else
    -- The release of a key we changed must match, even if ⌘ was let go first.
    if not M.held[code] then return false end
    M.held[code] = nil
  end
  local plain = event:copy()
  plain:setFlags({ shift = flags.shift, alt = flags.alt, ctrl = flags.ctrl, fn = flags.fn })
  return true, { plain }
end)

local function showState()
  if M.paused then
    M.menu:setTitle("⌘⏸")
  elseif M.remote then
    M.menu:setTitle("⌘→Win")
  else
    M.menu:setTitle("⌘")
  end
end

--- Run the key tap only while it is needed.
local function update()
  M.remote = remoteInFront()
  local want = M.remote and not M.paused
  -- isEnabled also notices when macOS switched the tap off.
  if want and not M.tap:isEnabled() then
    M.held = {}
    M.tap:start()
  elseif not want and M.tap:isEnabled() then
    M.tap:stop()
  end
  showState()
end

local function togglePause()
  M.paused = not M.paused
  update()
  hs.alert.show(M.paused and "快捷鍵：Mac" or "快捷鍵：遠端 Windows", 1)
end

M.menu = hs.menubar.new()
M.menu:setMenu(function()
  local keepTab = hs.settings.get(TAB_SETTING) == true
  return {
    { title = M.remote and "正在操作 TailRemote" or "沒有在操作 TailRemote", disabled = true },
    { title = "-" },
    { title = "⌘ 快捷鍵送到 Windows（⌃⌥⌘M）", checked = not M.paused, fn = togglePause },
    { title = "⌘Tab 留給 Mac", checked = keepTab, fn = function() hs.settings.set(TAB_SETTING, not keepTab) end },
  }
end)

M.pauseKey = hs.hotkey.bind({ "ctrl", "alt", "cmd" }, "m", togglePause)
M.watcher = hs.application.watcher.new(function(_, event)
  if event == hs.application.watcher.activated then update() end
end)
M.watcher:start()
-- Switching tabs changes only the window title, so look at it now and then.
M.timer = hs.timer.doEvery(0.4, function()
  local app = hs.application.frontmostApplication()
  if (app and BROWSERS[app:bundleID() or ""]) or M.tap:isEnabled() then update() end
end)

update()
if hs.accessibilityState(true) then
  hs.alert.show("MacWin 遠端鍵盤已啟動", 1.5)
else
  hs.alert.show("請到「系統設定 → 隱私權與安全性 → 輔助使用」允許 Hammerspoon，再按 Reload Config", 6)
end
