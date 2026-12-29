//! Windows side of deskhand: open windows, pictures of them, and the real mouse and keyboard.
use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::SeqCst};
use std::thread::sleep;
use std::time::{Duration, Instant};

use image::{imageops, RgbImage};
use windows::core::{BOOL, HSTRING, PCWSTR, PWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::{Dwm::*, Gdi::*};
use windows::Win32::Security::*;
use windows::Win32::Storage::{FileSystem::*, Packaging::Appx::GetPackageFamilyName, Xps::*};
use windows::Win32::System::Com::StructuredStorage::PropVariantToStringAlloc;
use windows::Win32::System::Com::{CoInitializeEx, CoTaskMemFree, COINIT_MULTITHREADED};
use windows::Win32::System::{DataExchange::*, Memory::*, Ole::{CF_DIB, CF_HDROP, CF_UNICODETEXT}};
use windows::Win32::System::{RemoteDesktop::*, StationsAndDesktops::*, SystemInformation::{GetLocalTime, GetTickCount}, Threading::*};
use windows::Win32::UI::Shell::PropertiesSystem::{IPropertyStore, SHGetPropertyStoreForWindow};
use windows::Win32::UI::Shell::{SHQueryUserNotificationState, QUERY_USER_NOTIFICATION_STATE};
use windows::Win32::UI::{HiDpi::*, Input::KeyboardAndMouse::*, WindowsAndMessaging::*};

/// Something deskhand will not or cannot do. The message is written for Claude to read.
#[derive(Debug)]
pub enum No {
    Refused(String),
    /// Windows offers no way to do this in the background.
    NeedsHands(String),
}

impl No {
    pub fn text(self) -> String {
        match self {
            No::Refused(why) | No::NeedsHands(why) => why,
        }
    }
}

pub type Res<T> = Result<T, No>;

pub fn refuse<T>(why: impl Into<String>) -> Res<T> {
    Err(No::Refused(why.into()))
}

/// A window handle as a plain number, which can be stored, compared and sent to Claude.
pub type Hwnd = isize;
/// (left, top, right, bottom)
pub type Area = (i32, i32, i32, i32);

fn h(hwnd: Hwnd) -> HWND {
    HWND(hwnd as *mut c_void)
}

pub static STOP: AtomicBool = AtomicBool::new(false); // set while the user is cancelling the running call

/// Sleep, unless the user cancels.
pub fn pause(seconds: f64) -> Res<()> {
    let end = Instant::now() + Duration::from_secs_f64(seconds.max(0.0));
    loop {
        if STOP.load(SeqCst) {
            return refuse("Cancelled by the user.");
        }
        let left = end.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Ok(());
        }
        sleep(left.min(Duration::from_millis(10)));
    }
}

fn nap(ms: u64) {
    sleep(Duration::from_millis(ms));
}

pub fn start() {
    let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
    let _ = unsafe { SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) }; // real pixels on every monitor
}

// ---------------------------------------------------------------- windows

pub struct Window {
    pub hwnd: Hwnd,
    pub class: String,
    pub title: String,
}

unsafe extern "system" fn collect(hwnd: HWND, list: LPARAM) -> BOOL {
    (*(list.0 as *mut Vec<Hwnd>)).push(hwnd.0 as Hwnd);
    true.into()
}

fn all_windows() -> Vec<Hwnd> {
    let mut found: Vec<Hwnd> = vec![];
    let _ = unsafe { EnumWindows(Some(collect), LPARAM(&mut found as *mut _ as isize)) };
    found
}

fn children(hwnd: Hwnd) -> Vec<Hwnd> {
    let mut found: Vec<Hwnd> = vec![];
    let _ = unsafe { EnumChildWindows(Some(h(hwnd)), Some(collect), LPARAM(&mut found as *mut _ as isize)) };
    found
}

pub fn class_name(hwnd: Hwnd) -> String {
    let mut buffer = [0u16; 256];
    let n = unsafe { GetClassNameW(h(hwnd), &mut buffer) };
    String::from_utf16_lossy(&buffer[..n.max(0) as usize])
}

pub fn title(hwnd: Hwnd) -> String {
    let mut buffer = [0u16; 512];
    let n = unsafe { GetWindowTextW(h(hwnd), &mut buffer) };
    String::from_utf16_lossy(&buffer[..n.max(0) as usize])
}

fn outer(hwnd: Hwnd) -> Area {
    let mut r = RECT::default();
    let _ = unsafe { GetWindowRect(h(hwnd), &mut r) };
    (r.left, r.top, r.right, r.bottom)
}

/// Visible edges on screen, without the invisible resize border.
pub fn frame(hwnd: Hwnd) -> Area {
    let mut r = RECT::default();
    let size = size_of::<RECT>() as u32;
    match unsafe { DwmGetWindowAttribute(h(hwnd), DWMWA_EXTENDED_FRAME_BOUNDS, &mut r as *mut _ as _, size) } {
        Ok(()) => (r.left, r.top, r.right, r.bottom),
        Err(_) => outer(hwnd),
    }
}

pub fn exists(hwnd: Hwnd) -> bool {
    unsafe { IsWindow(Some(h(hwnd))) }.as_bool()
}

pub fn visible(hwnd: Hwnd) -> bool {
    unsafe { IsWindowVisible(h(hwnd)) }.as_bool()
}

pub fn enabled(hwnd: Hwnd) -> bool {
    unsafe { IsWindowEnabled(h(hwnd)) }.as_bool()
}

/// Every window really on this desktop, front to back. Cloaked ones are suspended or on another desktop.
fn shown() -> Vec<Hwnd> {
    let mut found = all_windows();
    found.retain(|&hwnd| {
        let mut cloaked = 0u32;
        let _ = unsafe { DwmGetWindowAttribute(h(hwnd), DWMWA_CLOAKED, &mut cloaked as *mut _ as _, 4) };
        let (left, top, right, bottom) = frame(hwnd);
        visible(hwnd) && cloaked == 0 && right - left > 1 && bottom - top > 1
    });
    found
}

/// Desktop and taskbar.
pub fn shell(class: &str) -> bool {
    matches!(class, "Progman" | "WorkerW" | "Shell_TrayWnd" | "Shell_SecondaryTrayWnd")
}

/// Main windows, front to back.
pub fn windows() -> Vec<Window> {
    let owned = |hwnd| unsafe { GetWindow(h(hwnd), GW_OWNER) }.is_ok_and(|owner| !owner.is_invalid());
    let all = shown().into_iter().filter(|&hwnd| !owned(hwnd));
    all.map(|hwnd| Window { hwnd, class: class_name(hwnd), title: title(hwnd) })
        .filter(|x| !x.title.is_empty() && !shell(&x.class))
        .collect()
}

pub fn root_owner(hwnd: Hwnd) -> Hwnd {
    unsafe { GetAncestor(h(hwnd), GA_ROOTOWNER) }.0 as Hwnd
}

fn thread_of(hwnd: Hwnd) -> u32 {
    unsafe { GetWindowThreadProcessId(h(hwnd), None) }
}

/// Dialogs, menus and dropdowns that belong to a main window, front to back.
pub fn popups(hwnd: Hwnd) -> Vec<Hwnd> {
    let mut found = shown();
    found.retain(|&p| {
        p != hwnd && (root_owner(p) == hwnd || class_name(p) == "#32768" && thread_of(p) == thread_of(hwnd))
    });
    found
}

fn pid_of(hwnd: Hwnd) -> u32 {
    let mut pid = 0;
    unsafe { GetWindowThreadProcessId(h(hwnd), Some(&mut pid)) };
    pid
}

/// The process behind a window. Store apps sit in a frame owned by Windows, so look inside it.
pub fn app_pid(hwnd: Hwnd) -> u32 {
    let own = pid_of(hwnd);
    if class_name(hwnd) != "ApplicationFrameWindow" {
        return own;
    }
    children(hwnd).into_iter().map(pid_of).find(|&pid| pid != own).unwrap_or(own)
}

/// True for the frame of a Store app that has not moved in yet, or that is minimised.
pub fn vacant(hwnd: Hwnd) -> bool {
    class_name(hwnd) == "ApplicationFrameWindow" && app_pid(hwnd) == pid_of(hwnd)
}

const APP_ID: PROPERTYKEY = PROPERTYKEY {
    fmtid: windows::core::GUID::from_u128(0x9F4C2855_9F79_4B39_A8D0_E1D42DE1D5F3),
    pid: 5,
};

/// The app id Windows writes on a Store app's frame, which is there even while the frame is vacant. "" if none.
pub fn frame_app(hwnd: Hwnd) -> String {
    let read = || unsafe {
        let store: IPropertyStore = SHGetPropertyStoreForWindow(h(hwnd))?;
        let text = PropVariantToStringAlloc(&store.GetValue(&APP_ID)?)?;
        let app = text.to_string().unwrap_or_default();
        CoTaskMemFree(Some(text.0 as _));
        windows::core::Result::Ok(app)
    };
    read().unwrap_or_default()
}

struct Handle(HANDLE);

impl Drop for Handle {
    fn drop(&mut self) {
        let _ = unsafe { CloseHandle(self.0) };
    }
}

fn process(pid: u32) -> Option<Handle> {
    unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) }.ok().map(Handle)
}

/// (exe path, package family name), each "" when there is none or Windows will not say.
pub fn program(pid: u32) -> (String, String) {
    let Some(process) = process(pid) else { return Default::default() };
    let (mut exe, mut n) = ([0u16; 1024], 1024);
    let (mut package, mut m) = ([0u16; 256], 256);
    unsafe {
        let named = QueryFullProcessImageNameW(process.0, PROCESS_NAME_WIN32, PWSTR(exe.as_mut_ptr()), &mut n).is_ok();
        let packaged = GetPackageFamilyName(process.0, &mut m, Some(PWSTR(package.as_mut_ptr()))) == ERROR_SUCCESS;
        (
            if named { String::from_utf16_lossy(&exe[..n as usize]) } else { String::new() },
            if packaged { String::from_utf16_lossy(&package[..m.max(1) as usize - 1]) } else { String::new() },
        )
    }
}

/// The product name written inside an exe, such as "Google Chrome".
pub fn description(exe: &str) -> String {
    let path = HSTRING::from(exe);
    unsafe {
        let mut data = vec![0u8; GetFileVersionInfoSizeW(&path, None) as usize];
        if data.is_empty() || GetFileVersionInfoW(&path, None, data.len() as u32, data.as_mut_ptr() as _).is_err() {
            return String::new();
        }
        let (mut at, mut n) = (std::ptr::null_mut(), 0);
        let ask = |key: &str, at: &mut *mut c_void, n: &mut u32| {
            VerQueryValueW(data.as_ptr() as _, &HSTRING::from(key), at, n).as_bool() && *n > 0
        };
        if !ask("\\VarFileInfo\\Translation", &mut at, &mut n) || n < 4 {
            return String::new();
        }
        let (language, page) = (*(at as *const u16), *(at as *const u16).add(1));
        if !ask(&format!("\\StringFileInfo\\{language:04x}{page:04x}\\FileDescription"), &mut at, &mut n) {
            return String::new();
        }
        PCWSTR(at as _).to_string().unwrap_or_default().trim().to_string()
    }
}

/// True for a program running as administrator, which Windows shields from normal programs.
fn elevated(pid: u32) -> bool {
    let Some(process) = process(pid) else { return true };
    let mut token = HANDLE::default();
    if unsafe { OpenProcessToken(process.0, TOKEN_QUERY, &mut token) }.is_err() {
        return true;
    }
    let (token, mut state, mut n) = (Handle(token), TOKEN_ELEVATION::default(), 0);
    let size = size_of::<TOKEN_ELEVATION>() as u32;
    let _ = unsafe { GetTokenInformation(token.0, TokenElevation, Some(&mut state as *mut _ as _), size, &mut n) };
    state.TokenIsElevated != 0
}

// ---------------------------------------------------------------- pictures

/// True for windows the graphics card draws. Windows keeps no copy of those.
fn modern(hwnd: Hwnd) -> bool {
    unsafe { GetWindowLongW(h(hwnd), GWL_EXSTYLE) as u32 & WS_EX_NOREDIRECTIONBITMAP.0 != 0 }
}

/// (inside, everything) of a window as it draws itself, in a picture of its outer size.
fn drawings(hwnd: Hwnd, width: i32, height: i32) -> Option<(RgbImage, RgbImage)> {
    let header = BITMAPINFOHEADER {
        biSize: size_of::<BITMAPINFOHEADER>() as u32,
        biWidth: width,
        biHeight: -height,
        biPlanes: 1,
        biBitCount: 32,
        ..Default::default()
    };
    let info = BITMAPINFO { bmiHeader: header, ..Default::default() };
    let (mut inner, mut bits) = (RECT::default(), std::ptr::null_mut());
    unsafe {
        let _ = GetClientRect(h(hwnd), &mut inner);
        let bitmap = CreateDIBSection(None, &info, DIB_RGB_COLORS, &mut bits, None, 0).ok()?;
        let (dc, own) = (CreateCompatibleDC(None), GetDC(Some(h(hwnd))));
        let previous = SelectObject(dc, bitmap.into());
        let drawn = || {
            let _ = GdiFlush();
            let raw = std::slice::from_raw_parts(bits as *const u8, (width * height * 4) as usize);
            let rgb = raw.as_chunks::<4>().0.iter().flat_map(|p| [p[2], p[1], p[0]]).collect();
            RgbImage::from_raw(width as u32, height as u32, rgb)
        };
        // The finished copy Windows keeps of classic windows. Only the inside: around it the copy shows other windows.
        let _ = BitBlt(dc, 0, 0, inner.right, inner.bottom, Some(own), 0, 0, SRCCOPY);
        let inside = drawn().map(|image| cut(&image, (0, 0, inner.right, inner.bottom)));
        // Everything, frame included. Classic windows repaint for this and can come out half-drawn.
        let _ = PrintWindow(h(hwnd), dc, PRINT_WINDOW_FLAGS(2)); // PW_RENDERFULLCONTENT
        let everything = drawn();
        SelectObject(dc, previous);
        ReleaseDC(Some(h(hwnd)), own);
        let _ = DeleteDC(dc);
        let _ = DeleteObject(bitmap.into());
        Some((inside?, everything?))
    }
}

/// One window's own drawing, which works while other windows cover it. None if it draws nothing.
fn capture(hwnd: Hwnd) -> Option<RgbImage> {
    let (left, top, right, bottom) = outer(hwnd);
    if right - left < 1 || bottom - top < 1 {
        return None;
    }
    let (inside, mut image) = drawings(hwnd, right - left, bottom - top)?;
    if !modern(hwnd) && !blank(&inside) && unscaled(hwnd) {
        let (whole, mut corner) = (image.clone(), POINT::default());
        let _ = unsafe { ClientToScreen(h(hwnd), &mut corner) };
        imageops::replace(&mut image, &inside, (corner.x - left) as i64, (corner.y - top) as i64);
        for child in children(hwnd).into_iter().filter(|&c| visible(c)) {
            // a modern part inside a classic window, such as a web view
            let (l, t, r, b) = outer(child);
            let part = (l - left, t - top, r - left, b - top);
            if r - l > 1 && b - t > 1 && (modern(child) || cut(&image, part).iter().all(|&v| v == 0)) {
                imageops::replace(&mut image, &cut(&whole, part), part.0.max(0) as i64, part.1.max(0) as i64);
            }
        }
    }
    let (l, t, r, b) = frame(hwnd);
    let image = cut(&image, (l - left, t - top, r - left, b - top));
    (!blank(&image)).then_some(image)
}

/// The part of an area that lies inside the picture.
pub fn cut(image: &RgbImage, area: Area) -> RgbImage {
    let (w, h) = (image.width() as i32, image.height() as i32);
    let (l, t) = (area.0.clamp(0, w), area.1.clamp(0, h));
    let (r, b) = (area.2.clamp(l, w), area.3.clamp(t, h));
    imageops::crop_imm(image, l as u32, t as u32, (r - l) as u32, (b - t) as u32).to_image()
}

fn blank(image: &RgbImage) -> bool {
    let mut pixels = image.pixels();
    let first = pixels.next();
    first.is_none() || pixels.all(|p| Some(p) == first)
}

/// False when Windows enlarges an old app for a sharp display, because its copy is then in other pixels.
fn unscaled(hwnd: Hwnd) -> bool {
    let (mut x, mut y) = (0, 0);
    unsafe {
        let _ = GetDpiForMonitor(MonitorFromWindow(h(hwnd), MONITOR_DEFAULTTONEAREST), MDT_EFFECTIVE_DPI, &mut x, &mut y);
        GetDpiForWindow(h(hwnd)) == x
    }
}

/// A picture and the screen position of its corner.
#[derive(Clone, PartialEq)]
pub struct Shot {
    pub image: RgbImage,
    pub left: i32,
    pub top: i32,
}

/// The app as one picture, its popups on top.
pub fn picture(hwnd: Hwnd) -> Res<Shot> {
    if hung(hwnd) {
        return refuse("That app is not responding.");
    }
    let Some(main) = capture(hwnd) else {
        let why = if locked() { " because the PC is locked." } else { "." };
        return refuse(format!("That window gives a blank picture in the background{why}"));
    };
    let mut parts = vec![(frame(hwnd), main)];
    for p in popups(hwnd).into_iter().rev() {
        if let Some(shot) = capture(p) {
            parts.push((frame(p), shot));
        }
    }
    let edge = |f: fn(&Area) -> i32, max: bool| {
        let all = parts.iter().map(|(area, _)| f(area));
        if max { all.max() } else { all.min() }.unwrap_or(0)
    };
    let (left, top) = (edge(|a| a.0, false), edge(|a| a.1, false));
    let mut image = RgbImage::new((edge(|a| a.2, true) - left) as u32, (edge(|a| a.3, true) - top) as u32);
    for (area, shot) in &parts {
        imageops::replace(&mut image, shot, (area.0 - left) as i64, (area.1 - top) as i64);
    }
    Ok(Shot { image, left, top })
}

/// Bring a minimised window back behind everything else, without focus. True if it was minimised.
pub fn unminimise(hwnd: Hwnd) -> bool {
    if !minimised(hwnd) {
        return false;
    }
    let (had, began) = (front(), Instant::now());
    to_back(hwnd);
    let _ = unsafe { ShowWindow(h(hwnd), SW_SHOWNOACTIVATE) };
    to_back(hwnd);
    // a Store app needs a moment to move back into its frame
    while began.elapsed().as_millis() < 400 || vacant(hwnd) && began.elapsed().as_secs() < 3 {
        nap(30);
        if had != 0 && had != hwnd && front() == hwnd {
            nap(30); // see open_app
            hand_front(had); // Store apps take the focus here in spite of NOACTIVATE
            to_back(hwnd);
        }
    }
    true
}

fn minimised(hwnd: Hwnd) -> bool {
    unsafe { IsIconic(h(hwnd)) }.as_bool()
}

/// Behind every other window, so it does not turn up when the user closes the one in front.
pub fn to_back(hwnd: Hwnd) {
    let _ = unsafe { SetWindowPos(h(hwnd), Some(HWND_BOTTOM), 0, 0, 0, 0, SWP_NOSIZE | SWP_NOMOVE | SWP_NOACTIVATE) };
}

// ---------------------------------------------------------------- the user comes first

/// True while the lock screen or a UAC prompt has the PC (desktop check adapted from Windows-MCP).
pub fn locked() -> bool {
    unsafe {
        let Ok(desktop) = OpenInputDesktop(DESKTOP_CONTROL_FLAGS(0), false, DESKTOP_READOBJECTS) else { return true };
        let mut name = [0u16; 64];
        let _ = GetUserObjectInformationW(HANDLE(desktop.0), UOI_NAME, Some(name.as_mut_ptr() as _), 128, None);
        let _ = CloseDesktop(desktop);
        let (mut data, mut n) = (PWSTR::null(), 0);
        if WTSQuerySessionInformationW(None, WTS_CURRENT_SESSION, WTSSessionInfoEx, &mut data, &mut n).is_ok() {
            // The third number after the 8-byte header of WTSINFOEXW is 0 while the session is locked.
            let flags = *(data.0 as *const u32).add(4);
            WTSFreeMemory(data.0 as _);
            if flags == 0 {
                return true;
            }
        }
        PCWSTR(name.as_ptr()).to_string().unwrap_or_default().to_lowercase() != "default"
    }
}

/// True while a game, video or presentation fills the screen.
pub fn fullscreen() -> bool {
    let state = unsafe { SHQueryUserNotificationState() }.unwrap_or(QUERY_USER_NOTIFICATION_STATE(0));
    (2..=4).contains(&state.0)
}

// System time of my latest input and of the user's.
static MY_TICK: AtomicU32 = AtomicU32::new(0);
static USER_TICK: AtomicU32 = AtomicU32::new(0);

/// Seconds since the user last used the mouse or keyboard. My own input does not count.
pub fn idle() -> f64 {
    let mut last = LASTINPUTINFO { cbSize: size_of::<LASTINPUTINFO>() as u32, dwTime: 0 };
    let _ = unsafe { GetLastInputInfo(&mut last) };
    if (last.dwTime.wrapping_sub(MY_TICK.load(SeqCst)) as i32).abs() > 50 {
        USER_TICK.store(last.dwTime, SeqCst);
    }
    unsafe { GetTickCount() }.wrapping_sub(USER_TICK.load(SeqCst)) as f64 / 1000.0
}

const LATER: &str = "Try again later, or ask the user and then set interrupt.";

/// Wait until the user has let go of mouse and keyboard for some seconds. Waiting here costs no tokens, asking again
/// later does. own: a full-screen app is the one to use.
pub fn wait_for_pause(quiet: f64, own: bool) -> Res<()> {
    let end = Instant::now() + Duration::from_secs(90);
    loop {
        if fullscreen() && !own {
            // every time, because a game can start while I wait, and a controller looks idle
            return refuse(format!("The user is in a full-screen app. {LATER}"));
        }
        if idle() >= quiet {
            return Ok(());
        }
        if Instant::now() > end {
            return refuse(format!("The user is busy with the mouse or keyboard. {LATER}"));
        }
        pause(0.2)?;
    }
}

pub fn front() -> Hwnd {
    unsafe { GetForegroundWindow() }.0 as Hwnd
}

fn hung(hwnd: Hwnd) -> bool {
    unsafe { IsHungAppWindow(h(hwnd)) }.as_bool()
}

/// Windows lets only the program that got the latest input choose the front window. A mouse movement of zero pixels
/// counts as input and does nothing else.
fn nudge() {
    let _ = send(&[mouse(MOUSE_EVENT_FLAGS(0), 0, 0, 0)]);
}

/// Ask for a window to be in front, without waiting for it.
pub fn hand_front(hwnd: Hwnd) {
    nudge();
    let _ = unsafe { SetForegroundWindow(h(hwnd)) };
}

/// While this lives, no app can put itself in front, such as one that is just opening. The user still can: Windows ends
/// the lock when they click another window.
pub struct FrontLock;

impl FrontLock {
    pub fn new() -> FrontLock {
        nudge();
        let _ = unsafe { LockSetForegroundWindow(LSFW_LOCK) };
        FrontLock
    }
}

impl Drop for FrontLock {
    fn drop(&mut self) {
        nudge();
        let _ = unsafe { LockSetForegroundWindow(LSFW_UNLOCK) };
    }
}

/// Browsers stop working on a page once other windows cover all of it, and what they say about it goes stale. While this
/// lives, a single pixel of the window lies on top of everything, which is enough for them. Only for windows deskhand
/// opened itself: if it were killed in this moment, the window would stay that small.
pub struct Awake(Hwnd);

impl Awake {
    pub fn new(hwnd: Hwnd) -> Option<Awake> {
        if front() == hwnd || minimised(hwnd) || fullscreen() || locked() {
            return None;
        }
        let awake = Awake(hwnd);
        awake.on();
        nap(150); // until the browser has noticed
        for _ in 0..8 {
            // it hides the page while one of its menus is open, whatever is on top
            if page_of(hwnd).is_some() || !popups(hwnd).is_empty() {
                break;
            }
            awake.again();
        }
        Some(awake)
    }

    /// Sometimes a browser misses it, and its page stays hidden.
    pub fn again(&self) {
        self.off();
        nap(30);
        self.on();
        nap(150);
    }

    fn on(&self) {
        unsafe {
            SetWindowRgn(h(self.0), Some(CreateRectRgn(20, 20, 21, 21)), true);
            let _ = SetWindowPos(h(self.0), Some(HWND_TOPMOST), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
        }
    }

    fn off(&self) {
        let _ = unsafe { SetWindowPos(h(self.0), Some(HWND_NOTOPMOST), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE) };
        if front() != self.0 {
            to_back(self.0); // before it gets its size back, so it never flashes
        }
        unsafe { SetWindowRgn(h(self.0), None, true) };
    }

    /// The picture of a window only has what is inside its region.
    pub fn picture(&self) -> Res<Shot> {
        self.off();
        let shot = picture(self.0);
        self.on();
        shot
    }
}

impl Drop for Awake {
    fn drop(&mut self) {
        self.off();
    }
}

pub fn to_front(hwnd: Hwnd) -> Res<()> {
    if minimised(hwnd) {
        let _ = unsafe { ShowWindow(h(hwnd), SW_RESTORE) };
    }
    let hwnd = unsafe { GetLastActivePopup(h(hwnd)) }.0 as Hwnd; // an open dialog takes the keys, not the window under it
    for _ in 0..40 {
        hand_front(hwnd);
        if root_owner(front()) == root_owner(hwnd) {
            return Ok(());
        }
        nap(25);
    }
    refuse("Windows did not let me bring that window to the front.")
}

// ---------------------------------------------------------------- real mouse and keyboard

fn send(events: &[INPUT]) -> Res<()> {
    idle(); // notes the user's latest input before mine replaces it
    let sent = unsafe { SendInput(events, size_of::<INPUT>() as i32) };
    MY_TICK.store(unsafe { GetTickCount() }, SeqCst);
    if sent as usize != events.len() {
        return refuse("Windows blocked the mouse or keyboard input.");
    }
    Ok(())
}

fn mouse(flags: MOUSE_EVENT_FLAGS, dx: i32, dy: i32, data: i32) -> INPUT {
    let mi = MOUSEINPUT { dx, dy, mouseData: data as u32, dwFlags: flags, ..Default::default() };
    INPUT { r#type: INPUT_MOUSE, Anonymous: INPUT_0 { mi } }
}

fn extended(vk: u16) -> bool {
    matches!(vk, 33..=40 | 45 | 46 | 93)
}

fn scan(vk: u16) -> u32 {
    unsafe { MapVirtualKeyW(vk as u32, MAPVK_VK_TO_VSC) }
}

fn press(vk: u16, up: bool) -> INPUT {
    let mut flags = KEYBD_EVENT_FLAGS(0);
    if extended(vk) {
        flags |= KEYEVENTF_EXTENDEDKEY;
    }
    if up {
        flags |= KEYEVENTF_KEYUP;
    }
    let ki = KEYBDINPUT { wVk: VIRTUAL_KEY(vk), wScan: scan(vk) as u16, dwFlags: flags, ..Default::default() };
    INPUT { r#type: INPUT_KEYBOARD, Anonymous: INPUT_0 { ki } }
}

fn letter(unit: u16, up: bool) -> INPUT {
    let flags = if up { KEYEVENTF_UNICODE | KEYEVENTF_KEYUP } else { KEYEVENTF_UNICODE };
    let ki = KEYBDINPUT { wScan: unit, dwFlags: flags, ..Default::default() };
    INPUT { r#type: INPUT_KEYBOARD, Anonymous: INPUT_0 { ki } }
}

const CTRL: u16 = 17;
const SHIFT: u16 = 16;
const ALT: u16 = 18;

fn code(name: &str) -> Option<u16> {
    Some(match name {
        "enter" | "return" => 13,
        "esc" | "escape" => 27,
        "tab" => 9,
        "space" => 32,
        "backspace" => 8,
        "delete" | "del" => 46,
        "insert" | "ins" => 45,
        "home" => 36,
        "end" => 35,
        "pageup" | "pgup" => 33,
        "pagedown" | "pgdn" => 34,
        "up" => 38,
        "down" => 40,
        "left" => 37,
        "right" => 39,
        "ctrl" | "control" => CTRL,
        "shift" => SHIFT,
        "alt" => ALT,
        "menu" => 93,
        "plus" => 187,
        "minus" => 189,
        _ => match name.strip_prefix('f').and_then(|n| n.parse::<u16>().ok()) {
            Some(n) if (1..=12).contains(&n) => 111 + n,
            _ => return None,
        },
    })
}

/// "ctrl+shift+s" as key codes, or None for something that is not a key.
pub fn parse_keys(combo: &str) -> Option<Vec<u16>> {
    let mut out = vec![];
    for name in combo.split('+').map(|k| k.trim().to_lowercase()) {
        let mut letters = name.chars();
        match (code(&name), letters.next(), letters.next()) {
            (Some(vk), ..) => out.push(vk),
            (_, Some(c), None) if c.is_ascii_alphanumeric() => out.push(c.to_ascii_uppercase() as u16),
            (_, Some(c), None) => {
                let mut units = [0u16; 2];
                c.encode_utf16(&mut units);
                let found = unsafe { VkKeyScanW(units[0]) };
                if found == -1 {
                    return None;
                }
                if found >> 8 & 1 == 1 {
                    out.push(SHIFT);
                }
                out.push(found as u16 & 0xFF);
            }
            _ => return None,
        }
    }
    Some(out)
}

/// Several combinations in a row, such as "tab tab enter".
pub fn combos(text: &str) -> Res<Vec<Vec<u16>>> {
    let mut joined = text.to_string();
    while joined.contains(" +") || joined.contains("+ ") {
        joined = joined.replace(" +", "+").replace("+ ", "+");
    }
    joined.split_whitespace().map(|combo| {
        let low = combo.to_lowercase();
        let system = matches!(low.as_str(), "alt+tab" | "alt+esc" | "ctrl+esc" | "ctrl+shift+esc" | "ctrl+alt+delete");
        if system || low.split('+').any(|k| k == "win") {
            return refuse(format!("{combo} acts on Windows itself, not on the app."));
        }
        parse_keys(combo).ok_or_else(|| No::Refused(format!("I do not know the key \"{combo}\".")))
    }).collect()
}

fn cursor() -> (i32, i32) {
    let mut p = POINT::default();
    let _ = unsafe { GetCursorPos(&mut p) };
    (p.x, p.y)
}

#[derive(Clone, Copy, PartialEq)]
pub enum Button {
    Left,
    Right,
}

/// Tells whether a window belongs to the app.
pub type Mine = std::rc::Rc<dyn Fn(Hwnd) -> bool>;

/// The real mouse and keyboard, lent to one app. Stops as soon as the user takes the mouse back, and gives everything
/// back when dropped.
pub struct Hands {
    mine: Mine,
    at: Option<(i32, i32)>,
    last_click: Option<(Instant, (i32, i32))>,
    window: Hwnd,
    spot: (i32, i32),
}

impl Hands {
    /// Put an app in front and hand out the real mouse and keyboard.
    pub fn borrow(hwnd: Hwnd, mine: Mine, polite: bool) -> Res<Hands> {
        if locked() {
            return refuse("The PC is locked or showing a UAC prompt, so for now only steps in the background work.");
        }
        if elevated(app_pid(hwnd)) && !elevated(std::process::id()) {
            return refuse("That app runs as administrator, so Windows blocks my mouse and keyboard there.");
        }
        if polite {
            wait_for_pause(1.5, mine(front()))?;
        }
        let hands = Hands { mine, at: None, last_click: None, window: front(), spot: cursor() };
        to_front(hwnd)?;
        Ok(hands)
    }

    fn taken_over(&self) -> bool {
        let now = cursor();
        self.at.is_some_and(|at| (now.0 - at.0).abs().max((now.1 - at.1).abs()) > 4)
    }

    fn mouse_check(&self) -> Res<()> {
        pause(0.0)?;
        if self.taken_over() {
            return refuse("The user moved the mouse, so I stopped and left it with them.");
        }
        Ok(())
    }

    fn key_check(&self) -> Res<()> {
        self.mouse_check()?;
        if !(self.mine)(front()) {
            return refuse("Another window took the keyboard, so I stopped typing.");
        }
        Ok(())
    }

    fn glide(&mut self, x: f64, y: f64) -> Res<()> {
        let at = (x.round() as i32, y.round() as i32);
        self.at = Some(at);
        let all = |n| unsafe { GetSystemMetrics(n) } as i64; // all monitors
        let (left, top) = (all(SM_XVIRTUALSCREEN), all(SM_YVIRTUALSCREEN));
        let (width, height) = (all(SM_CXVIRTUALSCREEN), all(SM_CYVIRTUALSCREEN));
        // Windows wants 65536ths of the screen and rounds down, so round up here to hit the exact pixel.
        let part = |n: i64, of: i64| -((-n * 65536).div_euclid(of)) as i32;
        let flags = MOUSEEVENTF_MOVE | MOUSEEVENTF_ABSOLUTE | MOUSEEVENTF_VIRTUALDESK;
        send(&[mouse(flags, part(at.0 as i64 - left, width), part(at.1 as i64 - top, height), 0)])
    }

    fn reach(&self, (x, y): (f64, f64)) -> Res<()> {
        let (x, y) = (x.round() as i32, y.round() as i32);
        let hit = unsafe { WindowFromPoint(POINT { x, y }) }.0 as Hwnd;
        if (self.mine)(hit) {
            return Ok(());
        }
        let top = root_owner(hit);
        let name = if title(top).is_empty() { class_name(top) } else { title(top) };
        refuse(format!("That spot ({x},{y} on screen) belongs to another window: \"{name}\"."))
    }

    pub fn move_to(&mut self, at: (f64, f64)) -> Res<()> {
        self.mouse_check()?;
        self.reach(at)?;
        self.glide(at.0, at.1)?;
        nap(50);
        Ok(())
    }

    pub fn click(&mut self, at: (f64, f64), button: Button, count: u32, hold: &str) -> Res<()> {
        self.move_to(at)?;
        let here = self.at.unwrap_or_default();
        if let Some((when, _)) = self.last_click.filter(|last| last.1 == here) {
            // or Windows joins two clicks into a double-click
            let gap = Duration::from_millis(unsafe { GetDoubleClickTime() } as u64 + 50);
            sleep((when + gap).saturating_duration_since(Instant::now()));
        }
        let (down, up) = match button {
            Button::Left => (MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP),
            Button::Right => (MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP),
        };
        let held = if hold.is_empty() { vec![] } else { combos(hold)?.concat() };
        let mut done = send(&held.iter().map(|&k| press(k, false)).collect::<Vec<_>>());
        for _ in 0..count {
            if done.is_ok() {
                done = send(&[mouse(down, 0, 0, 0), mouse(up, 0, 0, 0)]);
                nap(60);
            }
        }
        let released = send(&held.iter().rev().map(|&k| press(k, true)).collect::<Vec<_>>());
        self.last_click = Some((Instant::now(), here));
        done.and(released)
    }

    pub fn scroll(&mut self, at: (f64, f64), pages: f64) -> Res<()> {
        self.move_to(at)?;
        for _ in 0..(pages.abs() * 5.0).round() as u32 {
            // five wheel steps are about a page
            send(&[mouse(MOUSEEVENTF_WHEEL, 0, 0, if pages > 0.0 { -120 } else { 120 })])?;
            nap(20);
        }
        Ok(())
    }

    pub fn drag(&mut self, path: &[(f64, f64)]) -> Res<()> {
        for &point in path {
            self.reach(point)?;
        }
        self.move_to(path[0])?;
        send(&[mouse(MOUSEEVENTF_LEFTDOWN, 0, 0, 0)])?;
        nap(100); // apps ignore a drag that moves in the same instant it starts
        let steps = (0.8 / 0.012 / (path.len() - 1) as f64).round().max(1.0) as u32;
        let mut along = || {
            for pair in path.windows(2) {
                let ((x1, y1), (x2, y2)) = (pair[0], pair[1]);
                for i in 1..=steps {
                    self.mouse_check()?;
                    let part = i as f64 / steps as f64;
                    self.glide(x1 + (x2 - x1) * part, y1 + (y2 - y1) * part)?;
                    nap(12);
                }
            }
            Ok(())
        };
        let moved = along();
        nap(100);
        moved.and(send(&[mouse(MOUSEEVENTF_LEFTUP, 0, 0, 0)]))
    }

    pub fn keys(&mut self, combos: &[Vec<u16>]) -> Res<()> {
        for keys in combos {
            self.key_check()?;
            let down = keys.iter().map(|&k| press(k, false));
            send(&down.chain(keys.iter().rev().map(|&k| press(k, true))).collect::<Vec<_>>())?;
            nap(30);
        }
        Ok(())
    }

    pub fn type_text(&mut self, text: &str) -> Res<()> {
        for (n, line) in text.replace("\r\n", "\n").split('\n').enumerate() {
            if n > 0 {
                self.keys(&[vec![13]])?;
            }
            let units: Vec<u16> = line.encode_utf16().collect(); // two halves for emoji, which Windows joins again
            for part in units.chunks(20) {
                self.key_check()?;
                send(&part.iter().flat_map(|&u| [letter(u, false), letter(u, true)]).collect::<Vec<_>>())?;
                nap(20);
            }
        }
        Ok(())
    }
}

impl Drop for Hands {
    fn drop(&mut self) {
        if self.taken_over() {
            return;
        }
        if exists(self.window) && (self.mine)(front()) && !(self.mine)(self.window) {
            let _ = to_front(self.window);
        }
        if self.at.is_some() {
            let _ = self.glide(self.spot.0 as f64, self.spot.1 as f64);
        }
    }
}

// ---------------------------------------------------------------- messages, which need no focus

fn ask(hwnd: Hwnd, message: u32, w: usize, l: isize, wait: u32) -> Option<usize> {
    let mut answer = 0;
    let sent = unsafe { SendMessageTimeoutW(h(hwnd), message, WPARAM(w), LPARAM(l), SMTO_ABORTIFHUNG, wait, Some(&mut answer)) };
    (sent.0 != 0).then_some(answer)
}

fn post(hwnd: Hwnd, message: u32, w: usize, l: isize) {
    let _ = unsafe { PostMessageW(Some(h(hwnd)), message, WPARAM(w), LPARAM(l)) };
}

/// What the X in the title bar does. The app may still ask to save.
pub fn close(hwnd: Hwnd) {
    post(hwnd, WM_SYSCOMMAND, SC_CLOSE as usize, 0);
}

/// Wait until an app has dealt with the last step, so the next one meets the new screen.
pub fn let_react(hwnd: Hwnd) -> Res<()> {
    ask(hwnd, WM_NULL, 0, 0, 2000);
    pause(0.1)
}

const EM_SETSEL: u32 = 0xB1;
const EM_REPLACESEL: u32 = 0xC2;

/// Put text into a classic text box, instead of its contents or after them.
pub fn insert_text(hwnd: Hwnd, text: &str, replace: bool) -> Res<()> {
    let end = ask(hwnd, WM_GETTEXTLENGTH, 0, 0, 3000).unwrap_or(0);
    let (from, to) = if replace { (0, -1) } else { (end, end as isize) };
    ask(hwnd, EM_SETSEL, from, to, 3000);
    let text = HSTRING::from(text.replace("\r\n", "\n").replace('\n', "\r\n"));
    match ask(hwnd, EM_REPLACESEL, 1, text.as_ptr() as isize, 3000) {
        Some(_) => Ok(()), // can be undone
        None => refuse("The text box did not answer."),
    }
}

/// The classic text box under a point of a window, whose keys can be sent by message. Lists could take them too, but
/// selecting a row in the background leaves their own cursor behind, so Delete or Enter might hit another row.
pub fn text_box_at(window: Hwnd, (x, y): (i32, i32)) -> Option<Hwnd> {
    let holds = |&c: &Hwnd| {
        let (l, t, r, b) = outer(c);
        visible(c) && l <= x && x < r && t <= y && y < b
    };
    let found = children(window).into_iter().filter(holds).min_by_key(|&c| {
        let (l, t, r, b) = outer(c);
        (r - l) as i64 * (b - t) as i64
    })?;
    class_name(found).to_lowercase().contains("edit").then_some(found)
}

/// True for one combination that a classic text box takes by message. Others need the real state of Ctrl or Shift.
pub fn takes_key(keys: &[u16]) -> bool {
    match keys {
        [vk] => !matches!(*vk, CTRL | SHIFT | ALT | 9), // Tab moves the focus, which a window in the background has not
        [CTRL, 65 | 90] => true, // select all and undo have messages of their own
        _ => false,
    }
}

pub fn send_key(hwnd: Hwnd, keys: &[u16]) {
    match keys {
        [vk] => {
            let l = 1 | (scan(*vk) as isize) << 16 | (extended(*vk) as isize) << 24;
            post(hwnd, WM_KEYDOWN, *vk as usize, l);
            post(hwnd, WM_KEYUP, *vk as usize, l | 0xC000_0000);
        }
        [CTRL, 65] => drop(ask(hwnd, EM_SETSEL, 0, -1, 3000)),
        [CTRL, 90] => drop(ask(hwnd, WM_UNDO, 0, 0, 3000)),
        _ => {}
    }
}

// Browsers, and the many apps built on one, take the mouse and keys for a page as messages. Such a click counts as a real
// one, but the window stays where it is and the user's mouse and keyboard stay theirs.

/// The part of a window that draws a web page, if it is the one at this point of the screen.
pub fn page_at(window: Hwnd, (x, y): (f64, f64)) -> Option<Hwnd> {
    let holds = |&c: &Hwnd| {
        let (l, t, r, b) = outer(c);
        class_name(c) == "Chrome_RenderWidgetHostHWND" && visible(c)
            && l as f64 <= x && x < r as f64 && t as f64 <= y && y < b as f64
    };
    children(window).into_iter().find(holds)
}

pub fn page_of(window: Hwnd) -> Option<Hwnd> {
    children(window).into_iter().find(|&c| class_name(c) == "Chrome_RenderWidgetHostHWND" && visible(c))
}

fn inside(page: Hwnd, (x, y): (f64, f64)) -> isize {
    let mut p = POINT { x: x.round() as i32, y: y.round() as i32 };
    let _ = unsafe { ScreenToClient(h(page), &mut p) };
    ((p.y as u16 as isize) << 16) | p.x as u16 as isize
}

/// How a mouse message says which keys are held. None for keys it has no place for.
pub fn page_hold(hold: &str) -> Res<Option<usize>> {
    let keys = if hold.is_empty() { vec![] } else { combos(hold)?.concat() };
    Ok(keys.iter().try_fold(0, |all, &key| match key {
        CTRL => Some(all | 8),
        SHIFT => Some(all | 4),
        _ => None,
    }))
}

/// A browser puts its window in front when it gets a click. While this lives it cannot, and if it managed to all the same,
/// the user's window comes back at once.
struct StayBehind {
    page: Hwnd,
    had: Hwnd,
    _lock: Option<FrontLock>,
}

impl StayBehind {
    fn new(page: Hwnd) -> StayBehind {
        let had = front();
        let behind = had != 0 && root_owner(had) != root_owner(page);
        StayBehind { page, had, _lock: behind.then(FrontLock::new) }
    }
}

impl Drop for StayBehind {
    fn drop(&mut self) {
        if self._lock.is_none() {
            return;
        }
        for _ in 0..15 {
            nap(10); // it answers the click a little later
            if root_owner(front()) == root_owner(self.page) {
                hand_front(self.had);
            }
        }
    }
}

pub fn page_click(page: Hwnd, at: (f64, f64), button: Button, twice: bool, hold: usize) {
    let _behind = StayBehind::new(page);
    let l = inside(page, at);
    let (down, up, double, held) = match button {
        Button::Left => (WM_LBUTTONDOWN, WM_LBUTTONUP, WM_LBUTTONDBLCLK, 1),
        Button::Right => (WM_RBUTTONDOWN, WM_RBUTTONUP, WM_RBUTTONDBLCLK, 2),
    };
    post(page, WM_MOUSEMOVE, hold, l);
    nap(30); // pages prepare for a click when the mouse arrives
    for press in [down, double].into_iter().take(1 + twice as usize) {
        post(page, press, held | hold, l);
        nap(40);
        post(page, up, hold, l);
    }
}

pub fn page_drag(page: Hwnd, path: &[(f64, f64)]) -> Res<()> {
    let _behind = StayBehind::new(page);
    let (first, last) = (path[0], path[path.len() - 1]);
    post(page, WM_MOUSEMOVE, 0, inside(page, first));
    post(page, WM_LBUTTONDOWN, 1, inside(page, first));
    nap(50);
    let steps = (0.4 / 0.012 / (path.len() - 1) as f64).round().max(1.0) as u32;
    let mut going = Ok(());
    'path: for pair in path.windows(2) {
        let ((x1, y1), (x2, y2)) = (pair[0], pair[1]);
        for i in 1..=steps {
            let part = i as f64 / steps as f64;
            post(page, WM_MOUSEMOVE, 1, inside(page, (x1 + (x2 - x1) * part, y1 + (y2 - y1) * part)));
            going = pause(0.012);
            if going.is_err() {
                break 'path;
            }
        }
    }
    post(page, WM_LBUTTONUP, 0, inside(page, last));
    going
}

pub fn page_text(page: Hwnd, text: &str) {
    for unit in text.encode_utf16() {
        post(page, WM_CHAR, unit as usize, 1);
    }
}

/// Keys that mean the same wherever the text cursor is: enter, tab, esc, up, down, page up and page down.
pub fn page_takes(keys: &[u16]) -> bool {
    matches!(keys, [13 | 9 | 27 | 38 | 40 | 33 | 34])
}

/// The command behind a shortcut that a classic menu bar shows, such as Save with Ctrl+S. None when it is greyed out,
/// missing or not the only one (matching rules from Cua Driver).
pub fn menu_command(hwnd: Hwnd, keys: &[u16]) -> Option<usize> {
    fn search(menu: HMENU, keys: &[u16], found: &mut Vec<Option<usize>>) {
        let mut info = MENUINFO { cbSize: size_of::<MENUINFO>() as u32, fMask: MIM_STYLE, ..Default::default() };
        let by_position = unsafe { GetMenuInfo(menu, &mut info) }.is_ok() && info.dwStyle.contains(MNS_NOTIFYBYPOS);
        for at in 0..unsafe { GetMenuItemCount(Some(menu)) }.max(0) {
            let sub = unsafe { GetSubMenu(menu, at) };
            if !sub.is_invalid() {
                search(sub, keys, found);
                continue;
            }
            let mut text = [0u16; 256];
            let n = unsafe { GetMenuStringW(menu, at as u32, Some(&mut text), MF_BYPOSITION) }.max(0) as usize;
            let text = String::from_utf16_lossy(&text[..n]);
            if text.split_once('\t').is_some_and(|(_, shown)| same_keys(shown, keys)) {
                let state = unsafe { GetMenuState(menu, at as u32, MF_BYPOSITION) };
                let id = unsafe { GetMenuItemID(menu, at) } as usize;
                let usable = state & (MF_GRAYED | MF_DISABLED).0 == 0 && (1..0xF000).contains(&id) && !by_position;
                found.push(usable.then_some(id));
            }
        }
    }
    let (menu, mut found) = (unsafe { GetMenu(h(hwnd)) }, vec![]);
    if !menu.is_invalid() && class_name(hwnd) != "#32768" {
        search(menu, keys, &mut found);
    }
    if let [Some(id)] = found[..] { Some(id) } else { None }
}

pub fn same_keys(shown: &str, keys: &[u16]) -> bool {
    let sorted = |mut k: Vec<u16>| {
        k.sort();
        k
    };
    parse_keys(shown).is_some_and(|k| sorted(k) == sorted(keys.to_vec()))
}

pub fn choose_menu(hwnd: Hwnd, id: usize) {
    post(hwnd, WM_COMMAND, id, 0);
}

// ---------------------------------------------------------------- clipboard and clock

/// The open clipboard. Whoever replaces what is on it needs a window, so this brings one nobody sees.
struct Clipboard(HWND);

impl Clipboard {
    fn open() -> Res<Clipboard> {
        let none = Default::default();
        let own = unsafe {
            CreateWindowExW(none, windows::core::w!("STATIC"), None, WS_POPUP, 0, 0, 0, 0, Some(HWND_MESSAGE), None, None, None)
        };
        let own = own.map_err(|why| No::Refused(format!("Windows did not open the clipboard: {why}")))?;
        for _ in 0..20 {
            if unsafe { OpenClipboard(Some(own)) }.is_ok() {
                return Ok(Clipboard(own));
            }
            nap(25);
        }
        let _ = unsafe { DestroyWindow(own) };
        refuse("Another app is using the clipboard right now. Try again.")
    }

    fn data(&self, format: u32) -> Option<Vec<u8>> {
        unsafe {
            IsClipboardFormatAvailable(format).ok()?;
            let memory = HGLOBAL(GetClipboardData(format).ok()?.0);
            let start = GlobalLock(memory) as *const u8;
            if start.is_null() {
                return None;
            }
            let data = std::slice::from_raw_parts(start, GlobalSize(memory)).to_vec();
            let _ = GlobalUnlock(memory);
            Some(data)
        }
    }

    /// Password managers and private browser windows mark what they copy with one of these.
    fn secret(&self) -> bool {
        let named = |name: &str| unsafe { RegisterClipboardFormatW(&HSTRING::from(name)) };
        let marked = |name| unsafe { IsClipboardFormatAvailable(named(name)) }.is_ok();
        let history = self.data(named("CanIncludeInClipboardHistory"));
        marked("ExcludeClipboardContentFromMonitorProcessing")
            || marked("Clipboard Viewer Ignore")
            || history.is_some_and(|value| value.iter().take(4).all(|&byte| byte == 0))
    }
}

impl Drop for Clipboard {
    fn drop(&mut self) {
        let _ = unsafe { CloseClipboard() };
        let _ = unsafe { DestroyWindow(self.0) };
    }
}

pub enum Copied {
    Text(String),
    Files(Vec<String>),
    Picture(RgbImage),
    Nothing,
}

fn wide(data: &[u8]) -> Vec<u16> {
    data.chunks_exact(2).map(|two| u16::from_le_bytes([two[0], two[1]])).collect()
}

pub fn copied() -> Res<Copied> {
    let clipboard = Clipboard::open()?;
    if clipboard.secret() {
        return refuse("What was copied is marked as secret, as password managers do. Only the user reads that.");
    }
    if let Some(data) = clipboard.data(CF_UNICODETEXT.0 as u32) {
        let text = wide(&data);
        let end = text.iter().position(|&unit| unit == 0).unwrap_or(text.len());
        return Ok(Copied::Text(String::from_utf16_lossy(&text[..end])));
    }
    if let Some(data) = clipboard.data(CF_HDROP.0 as u32) {
        let start = data.get(..4).map_or(0, |n| u32::from_le_bytes([n[0], n[1], n[2], n[3]]) as usize);
        let names = wide(data.get(start..).unwrap_or_default());
        return Ok(Copied::Files(names.split(|&unit| unit == 0).take_while(|n| !n.is_empty()).map(String::from_utf16_lossy).collect()));
    }
    Ok(clipboard.data(CF_DIB.0 as u32).and_then(|data| bitmap(&data)).map_or(Copied::Nothing, Copied::Picture))
}

/// A copied picture is a .bmp file without its first 14 bytes, which say where the pixels start.
fn bitmap(data: &[u8]) -> Option<RgbImage> {
    let number = |at: usize| data.get(at..at + 4).map(|n| u32::from_le_bytes([n[0], n[1], n[2], n[3]]));
    let (header, bits, packing, colours) = (number(0)?, number(12)? >> 16, number(16)?, number(32)?);
    let colours = if colours == 0 && bits <= 8 { 1 << bits } else { colours };
    let masks = if header == 40 && packing == 3 { 12 } else { 0 };
    let start = 14u32.checked_add(header)?.checked_add(masks)?.checked_add(colours.checked_mul(4)?)?;
    let mut file = b"BM".to_vec();
    for n in [14 + data.len() as u32, 0, start] {
        file.extend(n.to_le_bytes());
    }
    file.extend(data);
    Some(image::load_from_memory_with_format(&file, image::ImageFormat::Bmp).ok()?.to_rgb8())
}

pub fn copy(text: &str) -> Res<()> {
    let text: Vec<u16> = text.replace("\r\n", "\n").replace('\n', "\r\n").encode_utf16().chain([0]).collect();
    let clipboard = Clipboard::open()?;
    let put = || unsafe {
        let memory = GlobalAlloc(GMEM_MOVEABLE, text.len() * 2)?;
        let start = GlobalLock(memory) as *mut u16;
        if start.is_null() {
            return Err(windows::core::Error::from_thread());
        }
        std::ptr::copy_nonoverlapping(text.as_ptr(), start, text.len());
        let _ = GlobalUnlock(memory);
        EmptyClipboard()?;
        SetClipboardData(CF_UNICODETEXT.0 as u32, Some(HANDLE(memory.0))).map(|_| ())
    };
    let done = put().map_err(|why| No::Refused(format!("Windows did not take the text: {why}")));
    drop(clipboard);
    done
}

/// ("2026-12-27", "16:05:09") where the user is.
pub fn clock() -> (String, String) {
    let t = unsafe { GetLocalTime() };
    (format!("{}-{:02}-{:02}", t.wYear, t.wMonth, t.wDay), format!("{:02}:{:02}:{:02}", t.wHour, t.wMinute, t.wSecond))
}
