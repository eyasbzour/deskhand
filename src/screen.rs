//! What Claude knows about one window.
//!
//! Every element keeps one number for as long as the window lives, and after the first look Claude only hears what
//! changed. Reading less and calling less often is what keeps deskhand cheap.
use std::collections::{BTreeMap, HashMap, HashSet};
use std::rc::Rc;
use std::time::Instant;

use base64::{prelude::BASE64_STANDARD, Engine};
use image::{codecs::jpeg::JpegEncoder, imageops, ImageFormat, RgbImage};
use serde_json::{json, Value};

use crate::uia::{self, Can, Element, Id};
use crate::web;
use crate::win::{self, refuse, Area, Hwnd, No, Res, Shot};

// how much of a busy window to spell out
const PER_KIND: usize = 50;
const LOOSE_TEXT: usize = 1500;
const PAGE_TEXT: usize = 4000; // the same for a web page, which is mostly text
const VALUE: usize = 120;
const BACK: usize = 10;
const FOUND_VALUE: usize = 4000; // characters of a box that was asked for with find

/// One line, without the invisible direction marks Windows puts into dates.
fn tidy(text: &str) -> String {
    let hidden = |c| matches!(c, '\u{200b}' | '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}');
    let text: String = text.chars().filter(|&c| !hidden(c)).collect();
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn cut(text: &str, most: usize) -> String {
    let n = text.chars().count();
    if n <= most {
        return text.into();
    }
    format!("{}… (+{})", text.chars().take(most).collect::<String>(), n - most)
}

/// Long text for Claude, with its line breaks.
pub fn shorten(text: &str) -> String {
    cut(text, FOUND_VALUE)
}

/// A name without what people leave out or write differently: "Save &as…" and "Save as:" are both "save as".
fn plain(name: &str) -> String {
    let name = tidy(name).to_lowercase().replace(['…', '&'], "").replace("...", "").replace(['’', '‘'], "'");
    name.trim_matches([' ', ':']).into()
}

/// The name of an element as Claude would say it. Menu entries of browsers end with their shortcut, as in "Reload Ctrl+R".
fn said(e: &Element) -> String {
    let name = plain(&e.name);
    let keys = |word: &str| ["ctrl+", "alt+", "shift+"].iter().any(|key| word.starts_with(key));
    match name.match_indices(' ').find(|(at, _)| e.kind == "menu" && keys(&name[at + 1..])) {
        Some((at, _)) => plain(&name[..at]),
        None => name,
    }
}

/// A file name the way Explorer shows it, without the ending.
fn bare(name: &str) -> &str {
    match name.rsplit_once('.') {
        Some((stem, end))
            if !stem.is_empty()
                && (1..=5).contains(&end.chars().count())
                && end.chars().all(|c| c.is_alphanumeric() || c == '_') =>
        {
            stem
        }
        _ => name,
    }
}

fn quoted(text: &str) -> String {
    Value::from(text).to_string()
}

/// How alike two names are, from 0 to 1: the share of letters in common runs, longest run first.
fn alike(a: &[char], b: &[char]) -> f64 {
    fn common(a: &[char], b: &[char]) -> usize {
        let (mut best, mut at) = (0, (0, 0));
        for i in 0..a.len() {
            for j in 0..b.len() {
                let run = a[i..].iter().zip(&b[j..]).take_while(|(x, y)| x == y).count();
                if run > best {
                    (best, at) = (run, (i, j));
                }
            }
        }
        if best == 0 {
            return 0;
        }
        best + common(&a[..at.0], &b[..at.1]) + common(&a[at.0 + best..], &b[at.1 + best..])
    }
    2.0 * common(a, b) as f64 / (a.len() + b.len()).max(1) as f64
}

// ---------------------------------------------------------------- pictures

/// The largest size that no Claude model shrinks again, which would shift every coordinate, and its scale.
/// A picture costs one token per 28x28 pixels. The limits are 1568 tokens and 1568 pixels a side.
fn fit(image: &RgbImage, most: f64) -> (u32, u32, f64) {
    let mut scale = most;
    loop {
        let side = |n: u32| ((n as f64 * scale).round() as u32).max(1);
        let (width, height) = (side(image.width()), side(image.height()));
        if width.max(height) <= 1568 && width.div_ceil(28) * height.div_ceil(28) <= 1568 {
            return (width, height, scale);
        }
        scale *= 0.99;
    }
}

fn fitted(image: &RgbImage, most: f64) -> RgbImage {
    let (width, height, _) = fit(image, most);
    if (width, height) == image.dimensions() {
        return image.clone();
    }
    imageops::resize(image, width, height, imageops::FilterType::Lanczos3)
}

pub fn jpeg(image: &RgbImage, quality: u8) -> Vec<u8> {
    let mut data = vec![];
    let _ = image.write_with_encoder(JpegEncoder::new_with_quality(&mut data, quality));
    data
}

/// A picture that belongs to no window.
pub fn loose(image: &RgbImage) -> Value {
    encode(&fitted(image, 1.0))
}

fn encode(image: &RgbImage) -> Value {
    let (mut data, mut kind) = (std::io::Cursor::new(vec![]), "png");
    let _ = image.write_to(&mut data, ImageFormat::Png);
    if data.get_ref().len() > 1_000_000 {
        (data, kind) = (std::io::Cursor::new(jpeg(image, 85)), "jpeg"); // photos and video frames
    }
    json!({"type": "image", "data": BASE64_STANDARD.encode(data.get_ref()), "mimeType": format!("image/{kind}")})
}

/// What makes an element the same one as before. Lists give a row's id to another row when they scroll or sort.
type Key = (Id, Option<String>);

fn key(e: &Element) -> Key {
    (e.id.clone(), e.is_row().then(|| e.name.clone()))
}

fn identity(e: &Element) -> (&'static str, String, String) {
    (e.kind, e.name.clone(), if e.is_row() { String::new() } else { e.auto_id.clone() })
}

/// What to say about an element, and its full contents.
type Label = (String, String);

#[derive(Clone, PartialEq)]
pub struct State {
    pages: Vec<String>,
    labels: BTreeMap<u32, Label>,
    layers: BTreeMap<Hwnd, String>,
}

/// How the window picture Claude has maps to the screen.
struct Frame {
    dx: i32,
    dy: i32,
    scale: f64,
    size: (i32, i32),
}

pub type Fits<'a> = &'a dyn Fn(&Element) -> bool;

pub struct Screen {
    pub hwnd: Hwnd,
    numbers: HashMap<Key, u32>,
    elements: BTreeMap<u32, Rc<Element>>, // as last read
    labels: HashMap<u32, Label>,          // as last read
    told: HashMap<u32, Label>,            // as Claude last heard it
    now: Vec<u32>,                        // numbers on screen, front window first
    holder: HashMap<u32, u32>,            // number of a text -> number of the button, row or box it is part of
    layers: Vec<(Hwnd, String)>,          // windows read, front to back, with their titles
    browser: bool,
    pages: Vec<String>,   // addresses of the web pages in a browser window, frames included
    aside: HashSet<u32>,  // numbers of a browser's own buttons, which can be used but are not worth listing
    pub own: bool,        // deskhand opened this page
    pub awake: Option<win::Awake>,
    pub leaving: bool,    // a link was pressed, so another page is on its way
    pub private: bool,    // the browser shows something Claude may not see
    frame: Option<Frame>,
    pub focus: Option<u32>, // number of the box or list item used last
    pub list: Option<Rc<Element>>, // a drop-down list that was clicked but does not show its choices
    pub patience: f64,      // seconds a name gets to show up
    pub notes: Vec<String>,
}

impl Screen {
    pub fn new(hwnd: Hwnd, browser: bool) -> Screen {
        Screen {
            hwnd,
            browser,
            pages: vec![],
            aside: HashSet::new(),
            own: false,
            awake: None,
            leaving: false,
            private: false,
            numbers: HashMap::new(),
            elements: BTreeMap::new(),
            labels: HashMap::new(),
            told: HashMap::new(),
            now: vec![],
            holder: HashMap::new(),
            layers: vec![],
            frame: None,
            focus: None,
            list: None,
            patience: 3.0,
            notes: vec![],
        }
    }

    // ------------------------------------------------------------ reading

    pub fn read(&mut self) -> Res<()> {
        if self.awake.is_some() {
            self.page(); // a hidden page would look empty
        }
        let mut layers = win::popups(self.hwnd);
        // Behind a dialog that has to be answered first, nothing in the window can be used.
        if win::enabled(self.hwnd) || layers.is_empty() {
            layers.push(self.hwnd);
        }
        // every modern menu has the title PopupHost
        self.layers = layers.iter().map(|&hwnd| (hwnd, win::title(hwnd).replace("PopupHost", ""))).collect();
        let all = uia::elements(&layers)?;
        let around = |e: &Rc<Element>| {
            all.iter().any(|o| {
                let (x, y) = o.middle();
                !Rc::ptr_eq(o, e) && o.layer == e.layer && e.holds(x as f64, y as f64)
            })
        };
        // a nameless frame around real things says nothing
        let mut found: Vec<_> = all.iter().filter(|e| !e.name.is_empty() || e.kind != "control" || !around(e)).cloned().collect();
        if self.browser {
            let says = |e: &Element| e.kind != "text" || e.name.contains(char::is_alphanumeric); // not the comma between two links
            found.retain(|e| !e.only_layout() && says(e));
        }
        // Apps often rebuild a button with a new id. If only one thing vanished and only one like it came, it is the same.
        let alive: HashSet<Key> = found.iter().map(|e| key(e)).collect();
        let (mut lost, mut fresh) = (HashMap::<_, Vec<u32>>::new(), HashMap::<_, u32>::new());
        for (&n, e) in &self.elements {
            if !alive.contains(&key(e)) {
                lost.entry(identity(e)).or_default().push(n);
            }
        }
        for e in found.iter().filter(|e| !self.numbers.contains_key(&key(e))) {
            *fresh.entry(identity(e)).or_default() += 1;
        }
        self.now.clear();
        for e in found {
            let n = self.numbers.get(&key(&e)).copied().unwrap_or_else(|| {
                let same = lost.get(&identity(&e)).map_or(&[][..], |same| same);
                let n = match same {
                    [one] if !e.name.is_empty() && fresh[&identity(&e)] == 1 => *one,
                    _ => self.elements.keys().next_back().map_or(1, |last| last + 1),
                };
                self.numbers.insert(key(&e), n);
                n
            });
            self.elements.insert(n, e);
            self.now.push(n);
        }
        if self.browser {
            self.look_at_pages()?;
        }
        self.fold();
        Ok(())
    }

    fn look_at_pages(&mut self) -> Res<()> {
        let own: Vec<_> = self.now.iter().map(|n| (*n, self.elements[n].clone())).filter(|(_, e)| e.window == self.hwnd).collect();
        let pages: Vec<_> = own.iter().map(|(_, e)| e).filter(|e| e.kind == "document").collect();
        // while a dialog has to be answered first, only that is read, and the page behind it is still the same
        if self.layers.iter().any(|(hwnd, _)| *hwnd == self.hwnd) {
            self.pages.clear();
        }
        let shown = self.now.iter().map(|n| &self.elements[n]).filter(|e| e.kind == "document" && !e.content.is_empty());
        self.pages.extend(shown.map(|e| e.content.clone()));
        let inside = |e: &Element| {
            let (x, y) = e.middle();
            pages.iter().any(|page| page.holds(x as f64, y as f64))
        };
        self.aside = own.iter().filter(|(_, e)| e.kind != "tab" && !inside(e)).map(|(n, _)| *n).collect();
        self.private = self.pages.iter().any(|page| web::private(page));
        if self.private {
            self.now.clear();
        }
        self.allowed()
    }

    /// True for what a web page shows, false for the browser around it and for other apps.
    pub fn on_page(&self, e: &Element) -> bool {
        self.browser && e.window == self.hwnd && !self.aside.contains(&self.numbers[&key(e)])
    }

    /// Refuses a browser's settings, extensions and saved passwords.
    fn allowed(&self) -> Res<()> {
        if self.private {
            return refuse("The browser's own pages and extensions are never available, because passwords and settings are there.");
        }
        Ok(())
    }

    /// Refuses steps on pages that only the user may use, and on those that do not say which they are.
    pub fn may_act(&mut self) -> Res<()> {
        let end = Instant::now() + std::time::Duration::from_secs(5);
        while self.browser && self.pages.is_empty() {
            if Instant::now() > end {
                return refuse("I cannot tell which web page this is, so I will not touch it.");
            }
            win::pause(0.2)?;
            self.read()?;
        }
        if self.pages.iter().any(|page| web::claudes(page)) {
            return refuse("Claude's own pages are view only, because a click there could approve what Claude asks for.");
        }
        self.allowed()
    }

    /// Wait until a page that was just opened has something on it and stops growing.
    pub fn arrive(&mut self) -> Res<()> {
        let (began, mut last) = (Instant::now(), None);
        loop {
            self.read()?;
            let now = self.state();
            let filled = !self.pages.is_empty()
                && self.now.iter().any(|n| !self.aside.contains(n) && !matches!(self.elements[n].kind, "document" | "tab"));
            let passed = began.elapsed().as_secs_f64();
            if filled && (last.as_ref() == Some(&now) || passed > 4.0) || passed > 10.0 {
                return Ok(());
            }
            last = Some(now);
            win::pause(0.4)?;
        }
    }

    /// Text inside a button is part of the button, the cells of a table row are part of the row, and a text that only
    /// repeats a box is part of the box.
    fn fold(&mut self) {
        let mut holders: Vec<(u32, &Rc<Element>)> =
            self.now.iter().map(|&n| (n, &self.elements[&n])).filter(|(_, e)| e.is_holder() || e.is_box()).collect();
        holders.sort_by_key(|(_, e)| e.size());
        let (mut held, mut inner) = (HashMap::new(), HashMap::<u32, Vec<&str>>::new());
        for &n in &self.now {
            let e = &self.elements[&n];
            if !matches!(e.kind, "text" | "edit") {
                continue;
            }
            let (x, y) = e.middle();
            for &(h, outer) in &holders {
                if h == n || outer.layer != e.layer || !outer.holds(x as f64, y as f64) {
                    continue;
                }
                if !outer.is_holder() {
                    if e.kind == "text" && plain(&format!("{} {}", outer.name, outer.content)).contains(&plain(&e.name)) {
                        held.insert(n, h);
                        break;
                    }
                } else if e.kind == "text" || matches!(outer.kind, "item" | "row") {
                    held.insert(n, h);
                    inner.entry(h).or_default().push(if e.kind == "text" { &e.name } else { &e.content });
                    break;
                }
            }
        }
        for &n in &self.now {
            let label = label(&self.elements[&n], inner.get(&n).map_or(&[], |texts| texts));
            self.labels.insert(n, label);
        }
        self.holder = held;
    }

    /// One element for Claude, with its number.
    pub fn say(&mut self, n: u32) -> String {
        self.say_news(n, "")
    }

    fn say_news(&mut self, n: u32, old: &str) -> String {
        let text = self.describe(n, old);
        if self.elements[&n].kind == "text" { text } else { format!("{n} {text}") }
    }

    /// old: the contents before, to show the part of a long text that changed.
    fn describe(&mut self, n: u32, old: &str) -> String {
        let told = self.labels[&n].clone();
        self.told.insert(n, told.clone());
        let (mut label, value) = told;
        if value.is_empty() && old.is_empty() {
            return label; // but a box that was just emptied says so
        }
        let mut start = 0;
        if !old.is_empty() {
            start = old.chars().zip(value.chars()).take_while(|(a, b)| a == b).count();
            start = if start > VALUE - 20 { start - 20 } else { 0 };
        }
        let rest: String = value.chars().skip(start).collect();
        let more = if start > 0 { "…" } else { "" };
        label += &format!(" = {more}{}", quoted(&cut(&tidy(&rest), VALUE)));
        label
    }

    fn listed(&self, n: &u32) -> bool {
        !self.holder.contains_key(n) && !self.aside.contains(n)
    }

    /// Lines like "button: 3 Save | 5/8 Undo (grey)", one per kind. 5/8 are two that read the same.
    fn listing(&mut self, numbers: &[u32], prefix: &str) -> Vec<String> {
        let (mut groups, mut loose) = (Vec::<(&str, Vec<u32>)>::new(), vec![]);
        for n in numbers.iter().filter(|n| self.listed(n)) {
            let kind = self.elements[n].kind;
            if kind == "text" {
                loose.push(*n);
            } else if let Some((_, members)) = groups.iter_mut().find(|g| g.0 == kind) {
                members.push(*n);
            } else {
                groups.push((kind, vec![*n]));
            }
        }
        let mut lines = vec![];
        for (kind, members) in groups {
            let mut same = Vec::<(String, Vec<String>)>::new();
            for &n in members.iter().take(PER_KIND) {
                let text = self.describe(n, "");
                match same.iter_mut().find(|s| s.0 == text) {
                    Some((_, ns)) => ns.push(n.to_string()),
                    None => same.push((text, vec![n.to_string()])),
                }
            }
            let shown: Vec<_> = same.iter().map(|(text, ns)| format!("{} {text}", ns.join("/"))).collect();
            let more = members.len().saturating_sub(PER_KIND);
            let more = if more > 0 { format!(" | +{more} more") } else { String::new() };
            lines.push(format!("{prefix}{kind}: {}{more}", shown.join(" | ")));
        }
        if !loose.is_empty() {
            let mut texts: Vec<String> = vec![];
            for n in loose {
                let text = self.say(n);
                if !texts.contains(&text) {
                    texts.push(text);
                }
            }
            lines.push(format!("{prefix}text: {}", cut(&texts.join(" | "), if self.browser { PAGE_TEXT } else { LOOSE_TEXT })));
        }
        lines
    }

    pub fn everything(&mut self) -> Vec<String> {
        let front = self.layers.iter().filter(|(hwnd, title)| *hwnd != self.hwnd && !title.is_empty());
        let mut lines: Vec<String> = front.map(|(_, title)| format!("In front: \"{title}\"")).collect();
        lines.extend(self.listing(&self.now.clone(), ""));
        lines
    }

    /// Everything containing this text, with full contents.
    pub fn find(&mut self, text: &str) -> Vec<String> {
        let (want, mut lines) = (plain(text), vec![]);
        for n in self.now.iter().filter(|n| !self.holder.contains_key(n)) {
            let (e, (label, value)) = (&self.elements[n], &self.labels[n]);
            if lines.len() < PER_KIND && plain(&format!("{label} {} {value}", e.auto_id)).contains(&want) {
                self.told.insert(*n, self.labels[n].clone());
                let full = if value.is_empty() { String::new() } else { format!(" = {}", quoted(&cut(value, FOUND_VALUE))) };
                lines.push(if e.kind == "text" { format!("text: {label}") } else { format!("{} {n} {label}{full}", e.kind) });
            }
        }
        if lines.is_empty() {
            lines.push(format!(
                "Nothing on screen contains \"{text}\". A list may hold it further down: scroll, or click its full name."
            ));
        }
        lines
    }

    /// True when the list alone would leave Claude blind, as in games, drawings and view-only apps.
    pub fn too_little(&self) -> bool {
        self.now.iter().filter(|n| !self.elements[n].name.is_empty() && !self.holder.contains_key(n)).count() < 8
    }

    /// True when this text is on screen.
    pub fn shows(&self, text: &str) -> bool {
        let text = text.to_lowercase();
        self.now.iter().any(|n| {
            let (label, value) = &self.labels[n];
            label.to_lowercase().contains(&text) || value.to_lowercase().contains(&text)
        })
    }

    // ------------------------------------------------------------ what changed

    pub fn state(&self) -> State {
        let shown = self.now.iter().filter(|n| self.listed(n));
        State {
            pages: self.pages.clone(),
            labels: shown.map(|n| (*n, self.labels[n].clone())).collect(),
            layers: self.layers.iter().cloned().collect(),
        }
    }

    /// Report this element at the end even if it looks as before, because Claude just set it.
    pub fn confirm(&mut self, e: &Element) {
        self.told.insert(self.numbers[&key(e)], Default::default());
    }

    /// Only what Claude does not know yet. start is the state before the steps.
    pub fn news(&mut self, start: &State) -> Vec<String> {
        let (before, mut lines) = (&start.labels, vec![]);
        let layers = self.state().layers;
        let hwnds: std::collections::BTreeSet<_> = start.layers.keys().chain(layers.keys()).collect();
        for hwnd in hwnds {
            let title = |layers: &BTreeMap<Hwnd, String>| layers.get(hwnd).cloned().unwrap_or_default();
            let (old, new) = (title(&start.layers), title(&layers));
            if old == new {
                continue;
            }
            if *hwnd == self.hwnd {
                if !old.is_empty() && !new.is_empty() {
                    lines.push(format!("Title: \"{new}\""));
                }
            } else {
                lines.push(if new.is_empty() { format!("Closed \"{old}\".") } else { format!("Opened \"{new}\".") });
            }
        }
        let (mut changed, mut new, mut back) = (vec![], vec![], vec![]);
        for n in self.now.clone() {
            if !self.listed(&n) {
                continue;
            }
            match self.told.get(&n).or(before.get(&n)).cloned() {
                None => new.push(n),
                Some(known) if known != self.labels[&n] => {
                    let was = if known.0.is_empty() || known.0 == self.labels[&n].0 {
                        String::new()
                    } else {
                        format!("{} → ", known.0)
                    };
                    changed.push(was + self.say_news(n, &known.1).as_str());
                }
                Some(_) if !before.contains_key(&n) => back.push(n),
                Some(_) => {}
            }
        }
        if changed.len() + new.len() > 2 * PER_KIND {
            lines.extend(self.everything());
            return lines;
        }
        if !changed.is_empty() {
            lines.push(format!("changed: {}", changed.join(" | ")));
        }
        lines.extend(self.listing(&new, "new "));
        let some = |names: Vec<String>, most: usize| {
            let more = names.len().saturating_sub(most);
            let more = if more > 0 { format!(" | +{more} more") } else { String::new() };
            names[..names.len().min(most)].join(" | ") + more.as_str()
        };
        if !back.is_empty() {
            // Claude has the details from before
            let names = back.iter().map(|n| format!("{n} {}", cut(&self.labels[n].0, 40))).collect();
            lines.push(format!("back: {}", some(names, BACK)));
        }
        let gone = before.keys().filter(|n| {
            // what was in a closed menu or dialog went with it
            let e = &self.elements[n];
            !self.now.contains(n) && !e.name.is_empty() && self.layers.iter().any(|(hwnd, _)| *hwnd == e.window)
        });
        let gone: Vec<String> = gone.map(|n| cut(&self.labels[n].0, 40)).collect();
        if !gone.is_empty() {
            lines.push(format!("gone: {}", some(gone, 5)));
        }
        lines
    }

    /// Read until the app has reacted and come to rest, for two seconds at most. Returns the new picture.
    /// After a link that is eight seconds, because pages can take that long to come.
    pub fn settle(&mut self, start: &State, shot: &Option<Shot>, patient: bool) -> Res<Option<Shot>> {
        let (began, mut last) = (Instant::now(), None);
        loop {
            win::pause(0.1)?;
            self.read()?;
            // a page is never at rest as a picture, and taking one puts its window to sleep
            let now = (self.state(), if self.browser { None } else { self.shoot() });
            let moved = match self.leaving {
                true => now.0.pages != start.pages,
                false => now.0 != *start || !self.browser && now.1 != *shot,
            };
            let passed = began.elapsed().as_secs_f64();
            // some apps never stop moving
            let at_rest = last.as_ref().is_some_and(|l: &(State, _)| now.0 == l.0 && (now.1 == l.1 || passed > 0.8));
            let (short, long) = if self.leaving { (8.0, 8.0) } else if patient { (1.0, 2.0) } else { (0.1, 1.0) };
            if at_rest && (passed > short || moved) || passed > long {
                if now.0.pages != start.pages {
                    self.arrive()?;
                }
                return Ok(if self.browser { self.shoot() } else { now.1 });
            }
            last = Some(now);
        }
    }

    /// Where the picture changed without any element saying so, such as a drawing.
    /// On web pages that only counts when nothing else happened: pictures, advertisements and videos never stand still.
    pub fn silent_change(&self, before: &Option<Shot>, after: &Shot, start: &State, quiet: bool) -> Option<Area> {
        if self.browser && !quiet {
            return None;
        }
        let before = before.as_ref().filter(|b| b.image.dimensions() == after.image.dimensions())?;
        let (width, height) = (after.image.width() as i32, after.image.height() as i32);
        let mut changed: Vec<bool> = before.image.pixels().zip(after.image.pixels()).map(|(a, b)| {
            let [r, g, b] = [0, 1, 2].map(|i| a[i].abs_diff(b[i]) as u32);
            (r * 299 + g * 587 + b * 114) / 1000 > 12
        }).collect();
        let total = changed.iter().filter(|&&c| c).count();
        for n in start.labels.keys().chain(&self.now) {
            let e = &self.elements[n];
            if e.is_holder() || !self.now.contains(n) || start.labels.get(n) != Some(&self.labels[n]) {
                let across = (e.area.0 - after.left - 6).clamp(0, width)..(e.area.2 - after.left + 7).clamp(0, width);
                for y in (e.area.1 - after.top - 6).clamp(0, height)..(e.area.3 - after.top + 7).clamp(0, height) {
                    if across.start < across.end {
                        let row = (y * width) as usize;
                        changed[row + across.start as usize..row + across.end as usize].fill(false);
                    }
                }
            }
        }
        let (mut left, mut n) = ((width, height, 0, 0), 0);
        for (i, _) in changed.iter().enumerate().filter(|c| *c.1) {
            let (x, y) = (i as i32 % width, i as i32 / width);
            left = (left.0.min(x), left.1.min(y), left.2.max(x + 1), left.3.max(y + 1));
            n += 1;
        }
        (n as f64 > (total as f64 * 0.3).max(30.0)).then_some(left)
    }

    // ------------------------------------------------------------ pictures and coordinates

    pub fn shoot(&self) -> Option<Shot> {
        self.picture().ok()
    }

    fn picture(&self) -> Res<Shot> {
        match &self.awake {
            Some(awake) => awake.picture(),
            None => win::picture(self.hwnd),
        }
    }

    /// A page that nothing of can be seen takes no clicks, and it is not woken over a full-screen app.
    pub fn must_be_awake(&self) -> Res<()> {
        let why = match (win::locked(), win::fullscreen()) {
            (true, _) => "The PC is locked, and until the user unlocks it",
            (_, true) => "The user is in a full-screen app, and until they leave it",
            _ => return Ok(()),
        };
        if self.browser && !self.menu_open() && self.page().is_none() {
            return refuse(format!("{why} the browser does not react to this. Try again later."));
        }
        Ok(())
    }

    pub fn wake(&mut self) {
        if self.own && self.awake.is_none() {
            self.awake = win::Awake::new(self.hwnd);
        }
    }

    /// For the recording.
    pub fn snapshot(&self) -> Option<RgbImage> {
        self.allowed().ok()?;
        self.shoot().map(|shot| fitted(&shot.image, 1.0))
    }

    /// Fix what coordinates mean: pixels in the whole window picture.
    fn measure(&mut self, shot: &Shot) -> f64 {
        let (left, top, right, bottom) = win::frame(self.hwnd);
        let scale = fit(&shot.image, 1.0).2;
        self.frame = Some(Frame { dx: shot.left - left, dy: shot.top - top, scale, size: (right - left, bottom - top) });
        scale
    }

    /// (text, picture) of the whole window.
    pub fn whole(&mut self) -> Res<(String, Value)> {
        self.allowed()?;
        let shot = self.picture()?;
        self.measure(&shot);
        let image = fitted(&shot.image, 1.0);
        Ok((format!("Picture {}x{}.", image.width(), image.height()), encode(&image)))
    }

    /// (text, picture) of an area given in real pixels, with the coordinates Claude would use for it.
    pub fn part(&mut self, shot: &Shot, area: Area) -> (String, Value) {
        let scale = match &self.frame {
            Some(frame) => frame.scale,
            None => self.measure(shot),
        };
        let (width, height) = (shot.image.width() as i32, shot.image.height() as i32);
        let grow = |size: i32| ((200 - size).div_euclid(2)).max(20);
        let (x, y) = (grow(area.2 - area.0), grow(area.3 - area.1));
        let area = ((area.0 - x).max(0), (area.1 - y).max(0), (area.2 + x).min(width), (area.3 + y).min(height));
        let told = [area.0, area.1, area.2, area.3].map(|n| (n as f64 * scale).round() as i32);
        (format!("Changed area {told:?}:"), encode(&fitted(&win::cut(&shot.image, area), 1.0)))
    }

    /// (text, picture) of a region of the window picture, up to three times larger.
    pub fn zoom(&mut self, region: [f64; 4]) -> Res<(String, Value)> {
        if self.browser {
            self.read()?; // which also says whether this page may be seen
        }
        self.on_screen((region[0], region[1]))?; // refuses when there is no valid picture
        let scale = self.frame.as_ref().map_or(1.0, |frame| frame.scale);
        let shot = self.picture()?;
        let [left, top, right, bottom] = region.map(|n| (n / scale).round() as i32);
        let part = win::cut(&shot.image, (left, top, right, bottom));
        if part.is_empty() {
            return refuse("That region is empty. It is [left, top, right, bottom] in the window picture.");
        }
        let text = format!("Area {}. Coordinates still refer to the whole picture.", json!(region.map(|n| n.round() as i64)));
        Ok((text, encode(&fitted(&part, 3.0))))
    }

    /// Screen position of (x, y) in the window picture.
    pub fn on_screen(&self, at: (f64, f64)) -> Res<(f64, f64)> {
        let Some(frame) = &self.frame else {
            return refuse("Coordinates need a picture first: look with picture true.");
        };
        let (left, top, right, bottom) = win::frame(self.hwnd);
        if (right - left, bottom - top) != frame.size {
            return refuse("The window changed size since the last picture. Look again with picture true.");
        }
        Ok(((left + frame.dx) as f64 + at.0 / frame.scale, (top + frame.dy) as f64 + at.1 / frame.scale))
    }

    // ------------------------------------------------------------ what a step means

    fn on_now(&self) -> impl Iterator<Item = &Rc<Element>> {
        self.now.iter().map(|n| &self.elements[n])
    }

    /// Text and keys without a target go to the box or list item used last. After a button the app decides.
    pub fn use_next(&mut self, e: &Element) {
        self.focus = e.takes_focus().then(|| self.numbers[&key(e)]);
    }

    pub fn used(&self) -> Option<Rc<Element>> {
        self.focus.filter(|n| self.now.contains(n)).map(|n| self.elements[&n].clone())
    }

    /// Numbers of the boxes that take text.
    pub fn boxes(&self) -> Vec<u32> {
        let mut found = self.now.clone();
        found.retain(|n| self.elements[n].writable() && self.listed(n));
        found
    }

    pub fn element(&self, n: u32) -> Rc<Element> {
        self.elements[&n].clone()
    }

    /// The button or menu entry in the front window that announces this shortcut.
    pub fn shortcut(&self, keys: &[u16]) -> Option<Rc<Element>> {
        self.on_now().find(|e| e.layer == 0 && e.answers_to(keys)).cloned()
    }

    /// True while a menu or dialog is open over the window.
    pub fn covered(&self) -> bool {
        // in the background a browser window can lie above its own menu
        self.browser && self.layers.len() > 1 || self.layers.first().is_some_and(|(hwnd, _)| *hwnd != self.hwnd)
    }

    /// The part of the window that draws a web page. In a browser it is gone for a moment after the window was woken, and
    /// sometimes it has to be woken again.
    pub fn page(&self) -> Option<Hwnd> {
        // it stays hidden while one of the browser's own menus is open
        let tries = if self.browser && win::popups(self.hwnd).is_empty() { 60 } else { 1 };
        (0..tries).find_map(|n| {
            match &self.awake {
                Some(awake) if n % 8 == 7 => awake.again(),
                _ if n > 0 => std::thread::sleep(std::time::Duration::from_millis(25)),
                _ => {}
            }
            win::page_of(self.hwnd)
        })
    }

    /// Where keys for an open menu or list go. Without a page the browser's window passes them on.
    pub fn menu_keys(&self) -> Option<Hwnd> {
        self.menu_open().then(|| self.page().unwrap_or(self.hwnd))
    }

    /// True while a browser shows one of its own menus or lists. Unlike dialogs they have no title.
    pub fn menu_open(&self) -> bool {
        self.browser && self.layers.iter().any(|(hwnd, title)| *hwnd != self.hwnd && title.is_empty())
    }

    pub fn slider_at(&self, x: f64, y: f64) -> bool {
        self.on_now().any(|e| e.kind == "slider" && e.holds(x, y))
    }

    /// True when something has exactly this name.
    pub fn has(&mut self, name: &str) -> bool {
        self.on_now().any(|e| plain(&e.name) == plain(name))
    }

    /// The element for a number, a name on screen or [x, y]. None when nothing at [x, y] fits.
    pub fn target(&mut self, what: &Value, fits: Fits) -> Res<Option<Rc<Element>>> {
        if what.is_array() {
            let (x, y) = self.on_screen(point(what)?)?;
            let hits = self.on_now().filter(|e| e.holds(x, y) && fits(e));
            return Ok(hits.min_by_key(|e| (e.layer, e.size())).cloned());
        }
        let mut number = what.as_f64();
        if let Some(name) = what.as_str() {
            if plain(name).is_empty() {
                return refuse("A name cannot be empty.");
            }
            if let Some(found) = self.wait_for(name, fits)? {
                return Ok(Some(found));
            }
            number = name.parse::<u32>().ok().map(f64::from);
            if number.is_none() {
                return refuse(self.unknown(name));
            }
            let note = "Write element numbers without quotes, that is faster.";
            if !self.notes.iter().any(|n| n == note) {
                self.notes.push(note.into());
            }
        }
        let Some(number) = number else {
            return refuse("A target is an element number, a name on screen or [x, y].");
        };
        let n = number as u32;
        if n as f64 == number && self.now.contains(&n) {
            return Ok(Some(self.element(n)));
        }
        refuse(match self.labels.get(&n) {
            Some((label, _)) => format!("{n} {label} is no longer on screen."),
            None => format!("There is no element {number}."),
        })
    }

    /// What a box contains, or the text of anything else.
    pub fn value(&mut self, what: &Value) -> Res<String> {
        let e = self.target(what, &|e| e.is_box())?.ok_or_else(|| No::Refused("Nothing is at that spot.".into()))?;
        if e.password {
            return refuse(uia::PASSWORD);
        }
        Ok(if e.is_box() { uia::value(&e)? } else { e.name.clone() })
    }

    /// Give menus and dialogs a moment to open. A partial match counts only when no exact one shows up.
    fn wait_for(&mut self, name: &str, fits: Fits) -> Res<Option<Rc<Element>>> {
        // "12" is most likely the element with that number, but a calendar that is just opening has days with such names
        let number = name.parse().is_ok_and(|n: u32| self.now.contains(&n));
        let (began, mut revealed) = (Instant::now(), false);
        let mut patience = if number { self.patience.min(0.4) } else { self.patience };
        loop {
            let passed = began.elapsed().as_secs_f64();
            let found = self.named(name, fits, !number && passed >= self.patience / 3.0)?;
            if found.is_some() || revealed && passed > patience {
                return Ok(found);
            }
            if !revealed {
                revealed = true;
                let layers: Vec<Hwnd> = self.layers.iter().map(|l| l.0).collect();
                let coming = uia::reveal(&layers, name)? || bare(name) != name && uia::reveal(&layers, bare(name))?;
                if coming {
                    patience = patience.max(1.5); // some lists scroll slowly
                }
            }
            win::pause(0.2)?;
            self.read()?;
        }
    }

    fn named(&mut self, name: &str, fits: Fits, partly: bool) -> Res<Option<Rc<Element>>> {
        let want = plain(name);
        let short = bare(&want).to_string();
        let ways: [&dyn Fn(&str) -> bool; 3] = [&|text| text == want, &|text| text == short, &|text| text.contains(&want)];
        for (way, matches) in ways[..2 + partly as usize].iter().enumerate() {
            let mut hits: Vec<u32> = vec![];
            for n in self.now.iter().filter(|n| matches(&said(&self.elements[n]))) {
                if way == 2 && self.aside.contains(n) {
                    continue; // too easy to press by mistake
                }
                let n = *self.holder.get(n).unwrap_or(n);
                if !hits.contains(&n) {
                    hits.push(n);
                }
            }
            if hits.iter().any(|n| !self.aside.contains(n)) {
                hits.retain(|n| !self.aside.contains(n)); // the page comes before the browser around it
            }
            if hits.iter().any(|n| fits(&self.elements[n])) {
                hits.retain(|n| fits(&self.elements[n]));
            }
            let front = hits.iter().map(|n| self.elements[n].layer).min();
            hits.retain(|n| Some(self.elements[n].layer) == front);
            match hits[..] {
                [] => {}
                [n] => {
                    let found = said(&self.elements[&n]);
                    if found != want && found != short {
                        let note = format!("\"{name}\" matched {}.", self.say(n));
                        self.notes.push(note);
                    }
                    return Ok(Some(self.element(n)));
                }
                _ => {
                    let mut some = vec![];
                    for &n in hits.iter().take(8) {
                        let kind = self.elements[&n].kind;
                        some.push(format!("{kind} {}", self.say(n)));
                    }
                    let n = hits.len();
                    return refuse(format!("{n} things are called \"{name}\". Use a number: {}", some.join(" | ")));
                }
            }
        }
        Ok(None)
    }

    fn unknown(&mut self, name: &str) -> String {
        let want: Vec<char> = plain(name).chars().collect();
        let mut names = BTreeMap::new();
        for n in self.now.iter().filter(|n| !self.holder.contains_key(n)) {
            names.insert(plain(&self.elements[n].name).chars().take(100).collect::<Vec<char>>(), *n);
        }
        let mut close: Vec<(f64, u32)> = names.iter().map(|(text, n)| (alike(&want, text), *n)).collect();
        close.retain(|c| c.0 >= 0.5);
        close.sort_by(|a, b| b.0.total_cmp(&a.0));
        let close: Vec<String> = close.iter().take(5).map(|c| self.say(c.1)).collect();
        let similar = if close.is_empty() { String::new() } else { format!(" Similar: {}", close.join(" | ")) };
        format!("Nothing on screen is called \"{name}\".{similar}")
    }

    /// Where the mouse should click. A wide list row may only react on its text.
    pub fn spot(&self, e: &Rc<Element>) -> Res<(f64, f64)> {
        let inside = self.holder.iter().find(|(n, h)| {
            e.is_row() && Rc::ptr_eq(&self.elements[h], e) && self.elements[n].name == e.name
        });
        uia::place(inside.map_or(e, |(n, _)| &self.elements[n]))
    }

    /// The thing to scroll: the one named, the one around it, or the largest.
    pub fn scroller(&mut self, what: Option<&Value>) -> Res<Option<Rc<Element>>> {
        let scrolls = |e: &Element| e.can(Can::Scroll);
        let (x, y) = match what {
            None => return Ok(self.on_now().filter(|e| scrolls(e)).max_by_key(|e| e.size()).cloned()),
            Some(what) if what.is_array() => self.on_screen(point(what)?)?,
            Some(what) => match self.target(what, &scrolls)? {
                Some(e) if !scrolls(&e) => (e.middle().0 as f64, e.middle().1 as f64),
                found => return Ok(found),
            },
        };
        Ok(self.on_now().filter(|e| scrolls(e) && e.holds(x, y)).min_by_key(|e| e.size()).cloned())
    }
}

/// Make a picture agree with what changed between two later ones, so that this does not count as news.
pub fn ignore_change(shot: &mut Option<Shot>, before: &Option<Shot>, after: &Option<Shot>) {
    if let (Some(shot), Some(before), Some(after)) = (shot, before, after) {
        if shot.image.dimensions() == before.image.dimensions() && shot.image.dimensions() == after.image.dimensions() {
            for ((mine, old), new) in shot.image.pixels_mut().zip(before.image.pixels()).zip(after.image.pixels()) {
                if old != new {
                    *mine = *new;
                }
            }
        }
    }
}

/// [x, y] from Claude.
pub fn point(what: &Value) -> Res<(f64, f64)> {
    match what.as_array().map(|a| a.iter().map(Value::as_f64).collect::<Vec<_>>()).as_deref() {
        Some([Some(x), Some(y)]) => Ok((*x, *y)),
        _ => refuse(format!("{what} is not a point. Points are [x, y] in the window picture.")),
    }
}

fn label(e: &Element, inner: &[&str]) -> Label {
    let mut label = cut(tidy(&e.name).trim_end_matches([' ', ':']), 80);
    if label.is_empty() {
        label = if e.auto_id.is_empty() { "?".into() } else { format!("#{}", e.auto_id) };
    }
    for text in inner {
        let text = cut(&tidy(text), 60);
        if !text.is_empty() && !plain(&label).contains(&plain(&text)) {
            label += &format!("; {text}");
        }
    }
    let states = e.states();
    if !states.is_empty() {
        label += &format!(" ({})", states.join(", "));
    }
    (label, uia::value(e).unwrap_or_default())
}
