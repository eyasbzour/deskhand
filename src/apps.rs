//! Which app a window belongs to, what people call it, and how far Claude may go in it.
use std::cell::RefCell;
use std::path::Path;
use std::rc::Rc;

use windows::core::{Interface, Result as Win, GUID, HSTRING, PWSTR};
use windows::Win32::Foundation::PROPERTYKEY;
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNOACTIVATE;

use crate::win::{self, refuse, Hwnd, Res, Window};

#[derive(Clone, Copy, PartialEq)]
pub enum Limit {
    Full,
    Click,
    View,
    Never,
}

impl Limit {
    pub fn text(self) -> &'static str {
        match self {
            Limit::Full => "full control",
            Limit::Click => "clicks only",
            Limit::View => "view only",
            Limit::Never => "never",
        }
    }
}

/// Not an app, but approved and used like one.
pub const CLIPBOARD: &str = "clipboard";
// Which pages of a browser stay closed is in web.rs.
const BROWSERS: &str = "chrome msedge firefox mozilla.firefox brave opera vivaldi chromium zen librewolf thebrowsercompany.arc";
// Terminals and Claude are view only because a click or a key there could answer one of Claude's own permission prompts.
// Everything not listed gets full control.
const VIEW: &str = "claude windowsterminal microsoft.windowsterminal openconsole conhost cmd powershell pwsh \
    microsoft.powershell alacritty wezterm-gui";
const CLICK: &str = "code cursor windsurf devenv idea64 studio64 pycharm64 webstorm64 rider64";
const NEVER: &str = "1password bitwarden keepass keepassxc dashlane lastpass microsoft.sechealthui consent \
    credentialuibroker logonui lockapp";

pub fn browser(key: &str) -> bool {
    BROWSERS.split_whitespace().any(|k| k == key)
}

pub fn limit(key: &str, class: &str) -> Limit {
    let listed = |list: &str| list.split_whitespace().any(|k| k == key);
    // the last two are consoles, whatever program runs inside
    if listed(NEVER) {
        Limit::Never
    } else if listed(VIEW) || matches!(class, "ConsoleWindowClass" | "CASCADIA_HOSTING_WINDOW_CLASS") {
        Limit::View
    } else if listed(CLICK) {
        Limit::Click
    } else {
        Limit::Full
    }
}

fn stem(path: &str) -> String {
    Path::new(path).file_stem().map(|s| s.to_string_lossy().to_lowercase()).unwrap_or_default()
}

fn package_key(id: &str) -> String {
    id.split('_').next().unwrap_or_default().to_lowercase()
}

/// Stable id: the package name for Store apps, the exe name for others, "" for the desktop and taskbar.
pub fn key_of(hwnd: Hwnd) -> String {
    if win::shell(&win::class_name(hwnd)) {
        return String::new();
    }
    let (exe, package) = win::program(win::app_pid(hwnd));
    if stem(&exe) == "applicationframehost" {
        package_key(&win::frame_app(hwnd))
    } else if package.is_empty() {
        stem(&exe)
    } else {
        package_key(&package)
    }
}

/// True for an app's windows and everything inside or opened by them.
pub fn owns(key: &str, hwnd: Hwnd) -> bool {
    hwnd != 0 && key_of(win::root_owner(hwnd)) == key
}

#[derive(Clone)]
pub struct Entry {
    pub name: String,
    launch: String,
    target: String,
    pub key: String,
}

thread_local! {
    static START: RefCell<Option<Rc<Vec<Entry>>>> = const { RefCell::new(None) };
}

const LINK_TARGET: PROPERTYKEY =
    PROPERTYKEY { fmtid: GUID::from_u128(0xB9B4B3FC_2B51_4A42_B5D8_324146AFCF25), pid: 2 };

fn own(text: PWSTR) -> String {
    unsafe {
        let out = text.to_string().unwrap_or_default();
        CoTaskMemFree(Some(text.0 as _));
        out
    }
}

fn read_start_menu() -> Win<Vec<Entry>> {
    let mut found = vec![];
    unsafe {
        let folder: IShellItem = SHGetKnownFolderItem(&FOLDERID_AppsFolder, KF_FLAG_DEFAULT, None)?;
        let items: IEnumShellItems = folder.BindToHandler(None, &BHID_EnumItems)?;
        loop {
            let (mut item, mut n) = ([None], 0);
            if items.Next(&mut item, Some(&mut n)).is_err() || n == 0 {
                return Ok(found);
            }
            let Some(item) = item[0].take() else { return Ok(found) };
            let (Ok(name), Ok(launch)) =
                (item.GetDisplayName(SIGDN_NORMALDISPLAY), item.GetDisplayName(SIGDN_PARENTRELATIVEPARSING))
            else {
                continue;
            };
            let (name, launch) = (own(name), own(launch));
            let target = item.cast::<IShellItem2>().and_then(|i| i.GetString(&LINK_TARGET)).map(own).unwrap_or_default();
            let key = if launch.contains('!') {
                package_key(&launch)
            } else {
                let target = if target.is_empty() { &launch } else { &target };
                if !target.starts_with("::") {
                    stem(target)
                } else if launch == "Microsoft.Windows.Explorer" {
                    "explorer".into()
                } else {
                    launch.to_lowercase() // part of Windows itself, such as the Run box
                }
            };
            if !key.is_empty() {
                found.push(Entry { name, launch, target, key });
            }
        }
    }
}

/// Everything in the Start menu.
pub fn start_menu() -> Rc<Vec<Entry>> {
    START.with_borrow_mut(|kept| kept.get_or_insert_with(|| Rc::new(read_start_menu().unwrap_or_default())).clone())
}

pub fn forget_start_menu() {
    START.set(None);
}

pub fn name_of(key: &str, hwnd: Option<Hwnd>) -> String {
    // One program can have several entries, such as WinRAR and WinRAR help. The plain one is the shortest.
    let known = start_menu().iter().filter(|e| e.key == key).map(|e| e.name.clone()).min_by_key(|n| n.chars().count());
    known
        .or_else(|| hwnd.map(|hwnd| win::description(&win::program(win::app_pid(hwnd)).0)))
        .filter(|name| !name.is_empty())
        .unwrap_or_else(|| key.into())
}

/// Open windows by app, front to back.
pub fn running() -> Vec<(String, Vec<Window>)> {
    let mut out: Vec<(String, Vec<Window>)> = vec![];
    for window in win::windows() {
        let key = key_of(window.hwnd);
        match out.iter_mut().find(|(k, _)| *k == key) {
            Some((_, list)) => list.push(window),
            None if !key.is_empty() => out.push((key, vec![window])),
            None => {}
        }
    }
    out
}

pub fn windows_of(key: &str) -> Vec<Window> {
    running().into_iter().find(|(k, _)| k == key).map(|(_, list)| list).unwrap_or_default()
}

/// The key for an exact app name, or None. Never guesses, because the user approves the name they read.
pub fn find(name: &str) -> Option<String> {
    let wanted = name.trim().to_lowercase();
    let wanted = wanted.strip_suffix(".exe").unwrap_or(&wanted);
    if wanted == CLIPBOARD {
        return Some(CLIPBOARD.into());
    }
    let open = running();
    for (key, windows) in &open {
        if wanted == key || wanted == name_of(key, Some(windows[0].hwnd)).to_lowercase() {
            return Some(key.clone());
        }
    }
    let start = start_menu();
    let hits: Vec<_> = start.iter().filter(|e| e.name.to_lowercase() == wanted).map(|e| &e.key).collect();
    hits.iter().find(|k| open.iter().any(|(o, _)| o == **k)).or(hits.first()).map(|k| k.to_string())
}

pub fn similar(name: &str) -> Vec<String> {
    let name = name.to_lowercase();
    let mut names: Vec<String> = start_menu().iter().map(|e| e.name.clone()).collect();
    names.extend(running().iter().map(|(k, w)| name_of(k, Some(w[0].hwnd))));
    names.retain(|n| name.split_whitespace().any(|word| n.to_lowercase().contains(word)));
    names.sort();
    names.dedup();
    names.truncate(6);
    names
}

/// Open the Start menu entry the user approved by name.
pub fn launch(key: &str, name: &str) -> Res<()> {
    if std::env::var_os("DESKHAND_BROWSER_ARGS").is_some() && program_of(key).is_some_and(|exe| exe.to_lowercase().ends_with("\\chrome.exe")) {
        return launch_page(key, "about:blank", ""); // the self-test must not open the user's own browser
    }
    let start = start_menu();
    let entry = |name: &str| start.iter().rev().find(|e| e.key == key && e.name.to_lowercase() == name.to_lowercase());
    let Some(entry) = entry(name).or_else(|| entry(&name_of(key, None))) else {
        return refuse("It is not in the Start menu, so I cannot open it. Ask the user to open it.");
    };
    let path = HSTRING::from(format!("shell:AppsFolder\\{}", entry.launch));
    if unsafe { ShellExecuteW(None, None, &path, None, None, SW_SHOWNOACTIVATE) }.0 as isize <= 32 {
        return refuse("Windows could not open it.");
    }
    Ok(())
}

/// The program file of an app.
pub fn program_of(key: &str) -> Option<String> {
    let open = windows_of(key).first().map(|x| win::program(win::app_pid(x.hwnd)).0);
    open.or_else(|| start_menu().iter().find(|e| e.key == key).map(|e| e.target.clone()))
}

/// Open a web page in a new window of a browser.
pub fn launch_page(key: &str, page: &str, more: &str) -> Res<()> {
    let exe = program_of(key).unwrap_or_default();
    if !exe.to_lowercase().ends_with(".exe") {
        return refuse("I cannot find this browser's program. Ask the user to open it first.");
    }
    // the self-test gives its browser a profile of its own
    let own = std::env::var("DESKHAND_BROWSER_ARGS").unwrap_or_default();
    let more = if more.is_empty() { &own } else { more };
    let args = HSTRING::from(format!("{more} --new-window \"{page}\""));
    if unsafe { ShellExecuteW(None, None, &HSTRING::from(exe), &args, None, SW_SHOWNOACTIVATE) }.0 as isize <= 32 {
        return refuse("Windows could not open the browser.");
    }
    Ok(())
}
