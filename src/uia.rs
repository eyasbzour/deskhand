//! UI Automation: what is on an app's screen, and pressing or filling it without the mouse.
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::thread::sleep;
use std::time::Duration;

use windows::core::{Error, Interface, Result as Win, BSTR};
use windows::Win32::Foundation::HWND;
use windows::Win32::System::Com::*;
use windows::Win32::System::Ole::*;
use windows::Win32::System::Variant::*;
use windows::Win32::UI::Accessibility::*;

use crate::win::{self, refuse, Area, Hwnd, No, Res};

const GONE: u32 = 0x80040201;
const GREY: u32 = 0x80040200;
const TIMED_OUT: u32 = 0x80131505;
pub const PASSWORD: &str = "That is a password box. Only the user types there.";

const KINDS: [(UIA_CONTROLTYPE_ID, &str); 17] = [
    (UIA_ButtonControlTypeId, "button"),
    (UIA_SplitButtonControlTypeId, "split button"),
    (UIA_CheckBoxControlTypeId, "checkbox"),
    (UIA_RadioButtonControlTypeId, "radio"),
    (UIA_ComboBoxControlTypeId, "combo"),
    (UIA_EditControlTypeId, "edit"),
    (UIA_DocumentControlTypeId, "document"),
    (UIA_HyperlinkControlTypeId, "link"),
    (UIA_ListItemControlTypeId, "item"),
    (UIA_DataItemControlTypeId, "row"),
    (UIA_MenuItemControlTypeId, "menu"),
    (UIA_TabItemControlTypeId, "tab"),
    (UIA_TreeItemControlTypeId, "tree"),
    (UIA_SliderControlTypeId, "slider"),
    (UIA_SpinnerControlTypeId, "spinner"),
    (UIA_TextControlTypeId, "text"),
    (UIA_ToolTipControlTypeId, "text"),
];
// Parts of window frames and scroll bars. Steps cover what they do, so they would only cost reading.
const CLUTTER: [&str; 8] = [
    "Minimize", "Maximize", "Minimize-Restore", "Maximize-Restore", "UpButton", "DownButton", "UpPageButton", "DownPageButton",
];

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Can {
    Invoke,
    Toggle,
    Select,
    Expand,
    Legacy,
    Value,
    Range,
    Text,
    Scroll,
    Reveal,
}
use Can::*;

const PATTERNS: [(Can, UIA_PROPERTY_ID); 10] = [
    (Invoke, UIA_IsInvokePatternAvailablePropertyId),
    (Toggle, UIA_IsTogglePatternAvailablePropertyId),
    (Select, UIA_IsSelectionItemPatternAvailablePropertyId),
    (Expand, UIA_IsExpandCollapsePatternAvailablePropertyId),
    (Legacy, UIA_IsLegacyIAccessiblePatternAvailablePropertyId),
    (Value, UIA_IsValuePatternAvailablePropertyId),
    (Range, UIA_IsRangeValuePatternAvailablePropertyId),
    (Text, UIA_IsTextPatternAvailablePropertyId),
    (Scroll, UIA_IsScrollPatternAvailablePropertyId),
    (Reveal, UIA_IsScrollItemPatternAvailablePropertyId),
];

const PROPERTIES: [UIA_PROPERTY_ID; 19] = [
    UIA_RuntimeIdPropertyId,
    UIA_ControlTypePropertyId,
    UIA_NamePropertyId,
    UIA_AutomationIdPropertyId,
    UIA_ClassNamePropertyId,
    UIA_NativeWindowHandlePropertyId,
    UIA_IsEnabledPropertyId,
    UIA_IsPasswordPropertyId,
    UIA_AcceleratorKeyPropertyId,
    UIA_ValueValuePropertyId,
    UIA_ValueIsReadOnlyPropertyId,
    UIA_RangeValueValuePropertyId,
    UIA_ToggleToggleStatePropertyId,
    UIA_SelectionItemIsSelectedPropertyId,
    UIA_ExpandCollapseExpandCollapseStatePropertyId,
    UIA_LegacyIAccessibleDefaultActionPropertyId,
    UIA_ScrollVerticallyScrollablePropertyId,
    UIA_ScrollHorizontallyScrollablePropertyId,
    UIA_BoundingRectanglePropertyId,
];

// Ways to do what the mouse would, best first. One click on a file selects it, two open it.
const CLICK: [Can; 5] = [Select, Invoke, Toggle, Expand, Legacy];
const DOUBLE_CLICK: [Can; 3] = [Invoke, Expand, Legacy];

struct Client {
    uia: IUIAutomation2,
    on_screen: IUIAutomationCondition,
    cache: IUIAutomationCacheRequest,
}

thread_local! {
    static CLIENT: Client = connect().expect("Windows UI Automation is missing");
}

fn connect() -> Win<Client> {
    unsafe {
        let uia: IUIAutomation2 = CoCreateInstance(&CUIAutomation8, None, CLSCTX_INPROC_SERVER)?;
        // A frozen app must not freeze deskhand (client setup from Windows-MCP).
        uia.SetConnectionTimeout(2000)?;
        uia.SetTransactionTimeout(5000)?;
        // Or Windows tries to move the focus before every press, and waits 2 s when it cannot.
        uia.SetAutoSetFocus(false)?;
        // Kinds are filtered on our side: a condition with every kind in it takes ten times as long.
        let on_screen = uia.CreatePropertyCondition(UIA_IsOffscreenPropertyId, &VARIANT::from(false))?;
        let cache = uia.CreateCacheRequest()?;
        for id in PROPERTIES.into_iter().chain(PATTERNS.map(|p| p.1)) {
            cache.AddProperty(id)?;
        }
        Ok(Client { uia, on_screen, cache })
    }
}

fn with<T>(work: impl FnOnce(&Client) -> T) -> T {
    CLIENT.with(work)
}

/// COM error numbers as something Claude can act on.
impl From<Error> for No {
    fn from(error: Error) -> No {
        let code = error.code().0 as u32;
        No::Refused(match code {
            GONE => "That element is gone.".into(),
            GREY => "That element is greyed out.".into(),
            TIMED_OUT => "The app took too long to answer.".into(),
            _ => format!("The app refused ({code:#010x})."),
        })
    }
}

/// What makes an element the same one the next time Windows lists it.
#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub enum Id {
    Runtime(Vec<i32>),
    Looks(String),
}

pub struct Element {
    raw: IUIAutomationElement,
    pub layer: usize, // 0 is the window in front
    pub window: Hwnd,
    pub id: Id,
    pub kind: &'static str,
    pub name: String,
    pub auto_id: String,
    class: String,
    hwnd: Hwnd,
    enabled: bool,
    pub password: bool,
    accelerator: String,
    pub content: String,
    read_only: bool,
    amount: f64,
    toggled: i32,
    selected: bool,
    expanded: i32,
    default: String,
    vertical: bool,
    pub can: Vec<Can>,
    pub area: Area,
    useful: bool,
}

fn numbers(value: &VARIANT) -> Vec<i32> {
    unsafe {
        let inner = &value.Anonymous.Anonymous;
        if inner.vt != VARENUM(VT_ARRAY.0 | VT_I4.0) || inner.Anonymous.parray.is_null() {
            return vec![];
        }
        let array = inner.Anonymous.parray;
        let mut data = std::ptr::null_mut();
        if SafeArrayAccessData(array, &mut data).is_err() {
            return vec![];
        }
        let n = (*array).rgsabound[0].cElements as usize;
        let out = std::slice::from_raw_parts(data as *const i32, n).to_vec();
        let _ = SafeArrayUnaccessData(array);
        out
    }
}

impl Element {
    fn read(raw: IUIAutomationElement, layer: usize, window: Hwnd) -> Win<Element> {
        let get = |id| unsafe { raw.GetCachedPropertyValue(id) };
        let text = |id| get(id).map(|v| BSTR::try_from(&v).map(|s| s.to_string()).unwrap_or_default());
        let yes = |id| get(id).map(|v| bool::try_from(&v).unwrap_or(false));
        let number = |id| get(id).map(|v| i32::try_from(&v).unwrap_or(0));
        let mut can = vec![];
        for (pattern, id) in PATTERNS {
            if yes(id)? {
                can.push(pattern);
            }
        }
        let default = text(UIA_LegacyIAccessibleDefaultActionPropertyId)?;
        let vertical = yes(UIA_ScrollVerticallyScrollablePropertyId)?;
        let sideways = yes(UIA_ScrollHorizontallyScrollablePropertyId)?;
        can.retain(|&c| !(c == Legacy && default.is_empty() || c == Scroll && !vertical && !sideways));
        let control = number(UIA_ControlTypePropertyId)?;
        let known = KINDS.iter().find(|(id, _)| id.0 == control).map(|k| k.1);
        let auto_id = text(UIA_AutomationIdPropertyId)?;
        let class = text(UIA_ClassNamePropertyId)?;
        let mut name = text(UIA_NamePropertyId)?.split_whitespace().collect::<Vec<_>>().join(" ");
        if let (true, Some((title, _))) = (control == UIA_TabItemControlTypeId.0, name.rsplit_once(" - Memory usage - ")) {
            name = title.into(); // browsers add a number that never stands still
        }
        let kind = known.unwrap_or(if can.contains(&Scroll) { "scroll area" } else { "control" });
        let r = unsafe { raw.CachedBoundingRectangle()? };
        let area = (r.left, r.top, r.right, r.bottom);
        let id = match numbers(&get(UIA_RuntimeIdPropertyId)?) {
            id if id.is_empty() => Id::Looks(format!("{kind}|{name}|{auto_id}|{area:?}")),
            id => Id::Runtime(id),
        };
        let useful = (known.is_some() || can.contains(&Invoke) || can.contains(&Scroll))
            && !CLUTTER.contains(&&*auto_id)
            && !class.ends_with("CaptionButton"); // the same buttons in browsers
        Ok(Element {
            layer,
            window,
            id,
            kind,
            class,
            hwnd: number(UIA_NativeWindowHandlePropertyId)? as Hwnd,
            enabled: yes(UIA_IsEnabledPropertyId)?,
            password: yes(UIA_IsPasswordPropertyId)?,
            accelerator: text(UIA_AcceleratorKeyPropertyId)?,
            content: text(UIA_ValueValuePropertyId)?,
            read_only: yes(UIA_ValueIsReadOnlyPropertyId)?,
            amount: get(UIA_RangeValueValuePropertyId).map(|v| f64::try_from(&v).unwrap_or(0.0))?,
            toggled: number(UIA_ToggleToggleStatePropertyId)?,
            selected: yes(UIA_SelectionItemIsSelectedPropertyId)?,
            expanded: number(UIA_ExpandCollapseExpandCollapseStatePropertyId)?,
            useful,
            name,
            auto_id,
            default,
            vertical,
            can,
            area,
            raw,
        })
    }

    pub fn can(&self, what: Can) -> bool {
        self.can.contains(&what)
    }

    pub fn is_box(&self) -> bool {
        matches!(self.kind, "edit" | "document" | "combo" | "spinner" | "slider")
    }

    /// Something whose name also covers the texts inside it.
    pub fn is_holder(&self) -> bool {
        matches!(
            self.kind,
            "button" | "split button" | "checkbox" | "radio" | "link" | "item" | "row" | "menu" | "tab" | "tree" | "combo"
        )
    }

    pub fn is_row(&self) -> bool {
        matches!(self.kind, "item" | "row" | "tree")
    }

    /// Where keys go after a click on it.
    pub fn takes_focus(&self) -> bool {
        self.is_row() || matches!(self.kind, "edit" | "document" | "spinner")
    }

    pub fn pressable(&self) -> bool {
        self.kind != "text" && CLICK.iter().any(|&way| self.can(way))
    }

    /// True for rows and list items that only hold other things, as on most web pages. Those are listed themselves.
    pub fn only_layout(&self) -> bool {
        self.is_row() && ![Select, Invoke, Toggle, Expand].iter().any(|&way| self.can(way))
    }

    /// A classic text box with a window of its own, which takes text by message.
    fn native_box(&self) -> bool {
        self.hwnd != 0 && self.class.to_lowercase().contains("edit")
    }

    pub fn writable(&self) -> bool {
        self.is_box() && self.kind != "slider" && if self.can(Value) { !self.read_only } else { self.native_box() }
    }

    pub fn middle(&self) -> (i32, i32) {
        ((self.area.0 + self.area.2).div_euclid(2), (self.area.1 + self.area.3).div_euclid(2))
    }

    pub fn holds(&self, x: f64, y: f64) -> bool {
        self.area.0 as f64 <= x && x < self.area.2 as f64 && self.area.1 as f64 <= y && y < self.area.3 as f64
    }

    pub fn size(&self) -> i64 {
        (self.area.2 - self.area.0) as i64 * (self.area.3 - self.area.1) as i64
    }

    pub fn states(&self) -> Vec<&'static str> {
        let mut out = vec![];
        if self.can(Toggle) && (self.toggled != 0 || self.kind == "checkbox") {
            out.push(["off", "on", "mixed"][self.toggled.clamp(0, 2) as usize]);
        }
        for (yes, name) in [
            (self.selected, "selected"),
            (self.can(Expand) && self.expanded == 1, "open"),
            (!self.enabled, "grey"),
            (self.password, "password"),
        ] {
            if yes {
                out.push(name);
            }
        }
        out
    }

    /// True when this button or menu entry announces the shortcut, such as "Ctrl+S" or "Save (Ctrl+S)".
    pub fn answers_to(&self, keys: &[u16]) -> bool {
        let named = self.name.rsplit_once('(').map_or("", |(_, shown)| shown.trim_end_matches(')'));
        self.enabled && self.pressable() && [&*self.accelerator, named].iter().any(|k| !k.is_empty() && win::same_keys(k, keys))
    }

    fn pattern<T: Interface>(&self, id: UIA_PATTERN_ID) -> Win<T> {
        unsafe { self.raw.GetCurrentPatternAs(id) }
    }

    /// Windows itself answers for classic lists, toolbars and menus, and it does that with the user's mouse.
    fn borrows_mouse(&self) -> Win<bool> {
        let provider = unsafe { self.raw.CurrentProviderDescription()? }.to_string();
        Ok(self.hwnd == 0 && (provider.contains("MSAA Proxy") || provider.contains("ListView Item Proxy")))
    }
}

impl std::fmt::Display for Element {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        write!(f, "{} \"{}\"", self.kind, self.name.chars().take(60).collect::<String>())
    }
}

fn read(hwnd: Hwnd, layer: usize) -> Win<Vec<Element>> {
    let once = || {
        with(|c| unsafe {
            let root = c.uia.ElementFromHandle(HWND(hwnd as _))?;
            let found = root.FindAllBuildCache(TreeScope_Subtree, &c.on_screen, &c.cache)?;
            let all = (0..found.Length()?).map(|i| Element::read(found.GetElement(i)?, layer, hwnd));
            all.filter(|e| !e.as_ref().is_ok_and(|e| !e.useful)).collect::<Win<Vec<_>>>()
        })
    };
    for tries_left in (0..3).rev() {
        match once() {
            Err(_) if !win::visible(hwnd) => return Ok(vec![]), // a menu that closed while I was reading it
            Err(e) if e.code().0 as u32 == GONE && tries_left > 0 => sleep(Duration::from_millis(100)), // being rebuilt
            // a browser's list that is just closing: it has no title, and no longer answers
            Err(_) if win::title(hwnd).is_empty() && win::class_name(hwnd).starts_with("Chrome_WidgetWin") => return Ok(vec![]),
            done => return done,
        }
    }
    Ok(vec![])
}

/// Everything readable or usable in these windows. Of two things with one name in one spot, the usable one.
pub fn elements(hwnds: &[Hwnd]) -> Res<Vec<Rc<Element>>> {
    let (mut out, mut seen, mut ids) = (Vec::<Rc<Element>>::new(), HashMap::new(), HashSet::new());
    for (layer, &hwnd) in hwnds.iter().enumerate() {
        let mut found = read(hwnd, layer)?;
        // open lists and menus have no title, and never a page inside
        let chromium = win::class_name(hwnd).starts_with("Chrome_WidgetWin") && !win::title(hwnd).is_empty();
        if chromium && !found.iter().any(|e| e.kind == "document") {
            sleep(Duration::from_millis(700)); // Chromium builds this list only after someone first asks for it
            found = read(hwnd, layer)?;
        }
        for e in found {
            let named = if e.name.is_empty() { format!("{}|{}|{:?}", e.kind, e.auto_id, e.area) } else { e.name.clone() };
            // a menu can be listed again as part of the window behind it
            if e.size() <= 0 || !ids.insert(e.id.clone()) {
                continue;
            }
            match seen.entry((layer, named, e.middle())) {
                std::collections::hash_map::Entry::Vacant(spot) => {
                    spot.insert(out.len());
                    out.push(Rc::new(e));
                }
                std::collections::hash_map::Entry::Occupied(spot) => {
                    if e.pressable() && !out[*spot.get()].pressable() {
                        out[*spot.get()] = Rc::new(e);
                    }
                }
            }
        }
    }
    Ok(out)
}

/// Scroll the element with exactly this name into view. False when there is none further down.
pub fn reveal(hwnds: &[Hwnd], name: &str) -> Res<bool> {
    with(|c| unsafe {
        let far = c.uia.CreatePropertyCondition(UIA_IsScrollItemPatternAvailablePropertyId, &VARIANT::from(true))?;
        let named = &VARIANT::from(BSTR::from(name));
        let named = c.uia.CreatePropertyConditionEx(UIA_NamePropertyId, named, PropertyConditionFlags_IgnoreCase)?;
        let wanted = c.uia.CreateAndCondition(&far, &named)?;
        for &hwnd in hwnds {
            let Ok(root) = c.uia.ElementFromHandle(HWND(hwnd as _)) else { continue }; // a list that is just closing
            if let Ok(found) = root.FindFirst(TreeScope_Descendants, &wanted) {
                found.GetCurrentPatternAs::<IUIAutomationScrollItemPattern>(UIA_ScrollItemPatternId)?.ScrollIntoView()?;
                return Ok(true);
            }
        }
        Ok(false)
    })
}

pub fn press(e: &Element, twice: bool) -> Res<()> {
    if !e.enabled {
        return refuse(format!("{e} is greyed out."));
    }
    let ways: &[Can] = if twice { &DOUBLE_CLICK } else { &CLICK };
    let way = ways.iter().copied().find(|&way| e.can(way) && e.pressable());
    let by_click = matches!(way, Some(Invoke | Legacy));
    if by_click && e.auto_id == "Close" && e.borrows_mouse()? {
        win::close(e.window); // in the title bar
        return Ok(());
    }
    let only_double = way == Some(Legacy) && !twice && e.default.to_lowercase().contains("double");
    let way = match way {
        Some(way) if !only_double && !(by_click && e.borrows_mouse()?) => way,
        _ => {
            let what = if twice { "double-clicked" } else { "pressed" };
            return Err(No::NeedsHands(format!("{e} cannot be {what} in the background.")));
        }
    };
    let work = || unsafe {
        match way {
            Select => e.pattern::<IUIAutomationSelectionItemPattern>(UIA_SelectionItemPatternId)?.Select(),
            Invoke => e.pattern::<IUIAutomationInvokePattern>(UIA_InvokePatternId)?.Invoke(),
            Toggle => e.pattern::<IUIAutomationTogglePattern>(UIA_TogglePatternId)?.Toggle(),
            Legacy => e.pattern::<IUIAutomationLegacyIAccessiblePattern>(UIA_LegacyIAccessiblePatternId)?.DoDefaultAction(),
            _ => {
                let pattern = e.pattern::<IUIAutomationExpandCollapsePattern>(UIA_ExpandCollapsePatternId)?;
                if pattern.CurrentExpandCollapseState()? == ExpandCollapseState_Collapsed {
                    pattern.Expand()
                } else {
                    pattern.Collapse()
                }
            }
        }
    };
    match work() {
        // a press that opens a dialog can wait for the dialog to close
        Err(error) if error.code().0 as u32 != TIMED_OUT => Err(error.into()),
        _ => Ok(()),
    }
}

/// A number the way people write it: 5, 0.5, 12.25.
fn short(number: f64) -> String {
    let digits = if number == 0.0 { 0 } else { (5 - number.abs().log10().floor() as i32).clamp(0, 12) };
    let text = format!("{number:.*}", digits as usize);
    if text.contains('.') { text.trim_end_matches('0').trim_end_matches('.').into() } else { text }
}

/// What a box contains or a slider is set to.
pub fn value(e: &Element) -> Res<String> {
    if e.password || !e.is_box() {
        return Ok(String::new());
    }
    if !e.content.is_empty() {
        return Ok(e.content.clone());
    }
    if e.can(Range) {
        return Ok(short(e.amount));
    }
    if !e.can(Text) {
        return Ok(String::new());
    }
    let text = unsafe { e.pattern::<IUIAutomationTextPattern>(UIA_TextPatternId)?.DocumentRange()?.GetText(1_000_000)? };
    let text = text.to_string();
    // an empty box on a web page answers with its own name, or with a mark for "something is embedded here"
    let empty = e.kind == "edit" && (text == e.name || text.trim_matches('\u{fffc}').is_empty());
    Ok(if empty { String::new() } else { text })
}

/// Put text into a box, or a number into a slider. Returns a warning when the app did not take it.
pub fn fill(e: &Element, text: &str, replace: bool) -> Res<Option<String>> {
    if e.password {
        return refuse(PASSWORD);
    }
    if !e.enabled || e.kind != "slider" && e.can(Value) && e.read_only {
        return refuse(format!("{e} is greyed out or read-only."));
    }
    let current = || unsafe { e.pattern::<IUIAutomationValuePattern>(UIA_ValuePatternId)?.CurrentValue() };
    if e.native_box() {
        win::insert_text(e.hwnd, text, replace)?;
    } else if e.can(Value) && !e.read_only {
        let before = if replace || e.kind == "slider" { String::new() } else { current()?.to_string() };
        let pattern = e.pattern::<IUIAutomationValuePattern>(UIA_ValuePatternId)?;
        unsafe { pattern.SetValue(&BSTR::from(before + text))? };
    } else if e.can(Range) {
        let Ok(number) = text.trim_matches([' ', '%']).parse() else {
            return refuse(format!("{e} takes a number."));
        };
        unsafe { e.pattern::<IUIAutomationRangeValuePattern>(UIA_RangeValuePatternId)?.SetValue(number)? };
        return Ok(None);
    } else {
        return Err(No::NeedsHands(format!("{e} does not take text in the background.")));
    }
    let squash = |text: &str| text.split_whitespace().collect::<String>();
    for _ in 0..8 {
        sleep(Duration::from_millis(100)); // browsers take a moment
        let now = if e.can(Value) { current()?.to_string() } else { value(e)? };
        if squash(&now).contains(&squash(text)) {
            return Ok(None);
        }
    }
    Ok(Some(format!("{e} does not show the typed text.")))
}

pub fn scroll(e: &Element, pages: f64) -> Res<String> {
    let step = if pages > 0.0 { ScrollAmount_LargeIncrement } else { ScrollAmount_LargeDecrement };
    unsafe {
        let pattern = e.pattern::<IUIAutomationScrollPattern>(UIA_ScrollPatternId)?;
        for _ in 0..(pages.abs().round() as u32).max(1) {
            if e.vertical {
                pattern.Scroll(ScrollAmount_NoAmount, step)?;
            } else {
                pattern.Scroll(step, ScrollAmount_NoAmount)?;
            }
        }
        let at = if e.vertical { pattern.CurrentVerticalScrollPercent()? } else { pattern.CurrentHorizontalScrollPercent()? };
        Ok(format!("Scrolled to {at:.0}%."))
    }
}

/// Where to click the element right now, on screen.
pub fn place(e: &Element) -> Res<(f64, f64)> {
    unsafe {
        let r = e.raw.CurrentBoundingRectangle()?;
        let mut p = Default::default();
        // the app may know a better spot than the middle
        let known = e.raw.GetClickablePoint(&mut p).is_ok_and(|known| known.as_bool());
        if known && r.left <= p.x && p.x < r.right && r.top <= p.y && p.y < r.bottom {
            return Ok((p.x as f64, p.y as f64));
        }
        Ok(((r.left + r.right).div_euclid(2) as f64, (r.top + r.bottom).div_euclid(2) as f64))
    }
}

/// Bring something on a page into view, so that there is a place to click.
pub fn into_view(e: &Element) {
    if let Ok(pattern) = e.pattern::<IUIAutomationScrollItemPattern>(UIA_ScrollItemPatternId) {
        let _ = unsafe { pattern.ScrollIntoView() };
    }
}

/// Open the menu of a right-click without the mouse.
pub fn context_menu(e: &Element) -> Res<()> {
    let done = e.raw.cast::<IUIAutomationElement3>().and_then(|raw| unsafe { raw.ShowContextMenu() });
    done.map_err(|_| No::NeedsHands(format!("{e} opens no menu in the background.")))
}

/// True when text can be typed into it. A drop-down list of a web page only offers its choices.
pub fn takes_text(e: &Element) -> bool {
    unsafe { e.raw.GetCurrentPattern(UIA_TextPatternId) }.is_ok()
}

/// What a drop-down list shows right now.
pub fn chosen(e: &Element) -> Res<String> {
    Ok(unsafe { e.pattern::<IUIAutomationValuePattern>(UIA_ValuePatternId)?.CurrentValue()? }.to_string())
}

/// True when a drag may start at this point of a page without a mouse: on a canvas. On links, pictures and boxes that can
/// be moved, Windows would take over the drag, and that follows the real mouse into whatever window lies under it.
pub fn canvas_at(hwnd: Hwnd, x: f64, y: f64) -> Res<bool> {
    with(|c| unsafe {
        let pictures = c.uia.CreatePropertyCondition(UIA_ControlTypePropertyId, &VARIANT::from(UIA_ImageControlTypeId.0))?;
        let links = c.uia.CreatePropertyCondition(UIA_ControlTypePropertyId, &VARIANT::from(UIA_HyperlinkControlTypeId.0))?;
        let found = c.uia.ElementFromHandle(HWND(hwnd as _))?.FindAll(TreeScope_Descendants, &c.uia.CreateOrCondition(&pictures, &links)?)?;
        let mut canvas = false;
        for i in 0..found.Length()? {
            let e = found.GetElement(i)?;
            let r = e.CurrentBoundingRectangle()?;
            if r.left as f64 <= x && x < r.right as f64 && r.top as f64 <= y && y < r.bottom as f64 {
                // browsers call a canvas "image" and a picture "graphic"
                if e.CurrentLocalizedControlType()? != "image" {
                    return Ok(false);
                }
                canvas = true;
            }
        }
        Ok(canvas)
    })
}

pub fn focus(e: &Element) -> Res<()> {
    Ok(unsafe { e.raw.SetFocus() }?)
}

pub fn password_focused() -> Res<bool> {
    Ok(with(|c| unsafe { c.uia.GetFocusedElement()?.CurrentIsPassword() })?.as_bool())
}
