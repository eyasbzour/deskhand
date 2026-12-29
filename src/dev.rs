//! Browser developer tools: console, network and JavaScript of one page. Chrome only opens them to other programs with a
//! profile of its own, so this never reaches the pages the user is signed in to.
use std::collections::HashMap;
use std::fs;
use std::io::{Error, ErrorKind, Read, Write};
use std::net::TcpStream;
use std::path::Path;
use std::sync::{mpsc, Arc, Mutex};
use std::time::{Duration, Instant};

use serde_json::{json, Value};
use tungstenite::{client, Error as Broken, Message};

use crate::win::{self, refuse, No, Res};

pub const BLANK: &str = "about:blank";
const MOST_KEPT: usize = 2000;
const MOST_SHOWN: usize = 60;
const MOST_TEXT: usize = 6000;

struct Request {
    id: String,
    what: String, // GET https://example.com/a
    kind: String,
    began: f64,
    ended: String, // status, size and time, or why it failed
}

#[derive(Default)]
struct Log {
    console: Vec<(bool, String)>, // is it an error, and the text
    requests: Vec<Request>,
    answers: HashMap<u64, Value>,
    gone: bool,
}

pub struct Dev {
    ask: mpsc::Sender<String>,
    log: Arc<Mutex<Log>>,
    asked: u64,
    told: usize, // console lines Claude was already told about
}

pub fn cut(text: &str, most: usize) -> String {
    if text.chars().count() <= most {
        return text.into();
    }
    format!("{}… ({} characters)", text.chars().take(most).collect::<String>(), text.chars().count())
}

/// The arguments for a browser window with developer tools. The page itself comes once they are listening.
pub fn arguments(profile: &Path) -> String {
    format!(
        "--user-data-dir=\"{}\" --remote-debugging-port=0 --no-first-run --no-default-browser-check --disable-sync \
         --disable-extensions --allow-browser-signin=false --hide-crash-restore-bubble",
        profile.display()
    )
}

/// Where the browser with this profile listens. Only on this PC, and only while it runs.
fn port(profile: &Path) -> Option<u16> {
    let port = fs::read_to_string(profile.join("DevToolsActivePort")).ok()?.lines().next()?.parse().ok()?;
    TcpStream::connect_timeout(&([127, 0, 0, 1], port).into(), Duration::from_millis(500)).ok()?;
    Some(port)
}

fn pages(port: u16) -> Result<Vec<Value>, Error> {
    let mut stream = TcpStream::connect(("127.0.0.1", port))?;
    stream.set_read_timeout(Some(Duration::from_secs(2)))?;
    let ask = format!("GET /json/list HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\n\r\n"); // Chrome drops anything older than 1.1
    stream.write_all(ask.as_bytes())?;
    let mut got = vec![];
    let mut part = [0; 8192];
    // it may keep the connection open, so stop as soon as the list is complete
    loop {
        let n = stream.read(&mut part)?;
        got.extend_from_slice(&part[..n]);
        let text = String::from_utf8_lossy(&got);
        let list = text.split_once("\r\n\r\n").and_then(|(_, body)| serde_json::from_str(body).ok());
        match list {
            Some(list) => return Ok(list),
            None if n == 0 => return Err(ErrorKind::InvalidData.into()),
            None => {}
        }
    }
}

/// Text of something a page printed.
fn printed(value: &Value) -> String {
    match (&value["value"], value["description"].as_str()) {
        (Value::String(text), _) => text.clone(),
        (Value::Null, Some(text)) => text.into(),
        (Value::Null, None) => {
            let kind = value["unserializableValue"].as_str().or(value["subtype"].as_str()).or(value["type"].as_str());
            kind.unwrap_or_default().into()
        }
        (other, _) => other.to_string(),
    }
}

fn place(url: &Value, line: &Value) -> String {
    let url = url.as_str().unwrap_or_default();
    let name = url.split(['?', '#']).next().unwrap_or_default().rsplit('/').next().unwrap_or_default();
    match line.as_u64() {
        _ if url.is_empty() => String::new(),
        Some(line) => format!(" ({}:{})", if name.is_empty() { url } else { name }, line + 1),
        None => format!(" ({})", cut(url, 150)),
    }
}

impl Log {
    fn take(&mut self, message: &Value) {
        if let Some(id) = message["id"].as_u64() {
            self.answers.insert(id, message.clone());
            return;
        }
        let p = &message["params"];
        let id = p["requestId"].as_str().unwrap_or_default();
        match message["method"].as_str().unwrap_or_default() {
            "Runtime.consoleAPICalled" => {
                let kind = p["type"].as_str().unwrap_or("log");
                let text: Vec<_> = p["args"].as_array().into_iter().flatten().map(printed).collect();
                let at = &p["stackTrace"]["callFrames"][0];
                let error = matches!(kind, "error" | "assert");
                self.print(error, format!("{kind}: {}{}", text.join(" "), place(&at["url"], &at["lineNumber"])));
            }
            "Runtime.exceptionThrown" => {
                let it = &p["exceptionDetails"];
                let text = it["exception"]["description"].as_str().or(it["text"].as_str()).unwrap_or_default();
                let first = text.lines().next().unwrap_or_default();
                self.print(true, format!("uncaught: {first}{}", place(&it["url"], &it["lineNumber"])));
            }
            "Log.entryAdded" => {
                let it = &p["entry"];
                let level = it["level"].as_str().unwrap_or("info");
                let text = it["text"].as_str().unwrap_or_default();
                self.print(level == "error", format!("{level}: {text}{}", place(&it["url"], &it["lineNumber"])));
            }
            "Network.requestWillBeSent" => {
                let (request, began) = (&p["request"], p["timestamp"].as_f64().unwrap_or_default());
                let url = request["url"].as_str().unwrap_or_default();
                if url.starts_with("data:") {
                    return;
                }
                if let Some(moved) = p["redirectResponse"]["status"].as_u64() {
                    if let Some(old) = self.requests.iter_mut().rev().find(|r| r.id == id) {
                        old.ended = format!("{moved}, redirected");
                        old.id.clear(); // the next one goes on under the same id
                    }
                }
                if self.requests.len() < MOST_KEPT {
                    let method = request["method"].as_str().unwrap_or("GET");
                    let kind = p["type"].as_str().unwrap_or_default().to_lowercase();
                    self.requests.push(Request { id: id.into(), what: format!("{method} {url}"), kind, began, ended: String::new() });
                }
            }
            "Network.responseReceived" => {
                if let Some(it) = self.requests.iter_mut().rev().find(|r| r.id == id) {
                    it.ended = p["response"]["status"].to_string();
                }
            }
            "Network.loadingFinished" => {
                if let Some(it) = self.requests.iter_mut().rev().find(|r| r.id == id) {
                    let took = (p["timestamp"].as_f64().unwrap_or(it.began) - it.began) * 1000.0;
                    it.ended += &format!(", {:.1} kB, {took:.0} ms", p["encodedDataLength"].as_f64().unwrap_or_default() / 1000.0);
                }
            }
            "Network.loadingFailed" => {
                if let Some(it) = self.requests.iter_mut().rev().find(|r| r.id == id) {
                    let status = if it.ended.is_empty() { String::new() } else { format!("{}, ", it.ended) };
                    it.ended = format!("{status}failed: {}", p["errorText"].as_str().unwrap_or("unknown"));
                }
            }
            _ => {}
        }
    }

    fn print(&mut self, error: bool, text: String) {
        if self.console.len() < MOST_KEPT {
            self.console.push((error, cut(&text, 500)));
        }
    }
}

/// Everything goes through one thread, so what a page reports while Claude thinks is not lost.
fn serve(url: &str, port: u16, asks: mpsc::Receiver<String>, log: &Mutex<Log>) -> Result<(), Box<Broken>> {
    let stream = TcpStream::connect(("127.0.0.1", port)).map_err(|e| Box::new(e.into()))?;
    let (mut socket, _) = client(url, stream).map_err(|_| Box::new(Broken::ConnectionClosed))?;
    let _ = socket.get_ref().set_read_timeout(Some(Duration::from_millis(20)));
    loop {
        loop {
            match asks.try_recv() {
                Ok(text) => socket.send(Message::text(text))?,
                Err(mpsc::TryRecvError::Empty) => break,
                Err(mpsc::TryRecvError::Disconnected) => return Ok(()), // the window is no longer used
            }
        }
        match socket.read() {
            Ok(Message::Text(text)) => {
                if let Ok(message) = serde_json::from_str(&text) {
                    log.lock().unwrap().take(&message);
                }
            }
            Ok(_) => {}
            Err(Broken::Io(e)) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {}
            Err(why) => return Err(why.into()),
        }
    }
}

/// The pages that are open in the browser with this profile, by their ids.
pub fn open_pages(profile: &Path) -> Vec<String> {
    let open = port(profile).and_then(|port| pages(port).ok()).unwrap_or_default();
    open.iter().filter_map(|page| page["id"].as_str().map(String::from)).collect()
}

impl Dev {
    /// Connect to the empty page that was opened since these pages were.
    pub fn connect(profile: &Path, before: &[String]) -> Res<Dev> {
        let end = Instant::now() + Duration::from_secs(8);
        let (port, page) = loop {
            let found = port(profile).and_then(|port| {
                let new = |page: &Value| {
                    page["type"] == "page" && page["url"] == BLANK && page["id"].as_str().is_some_and(|id| before.iter().all(|b| b != id))
                };
                let page = pages(port).ok()?.into_iter().find(new)?;
                Some((port, page["webSocketDebuggerUrl"].as_str()?.to_string()))
            });
            match found {
                Some(found) => break found,
                None if Instant::now() > end => return refuse("The browser did not open its developer tools."),
                None => win::pause(0.1)?,
            }
        };
        let (ask, asks) = mpsc::channel();
        let log = Arc::new(Mutex::new(Log::default()));
        let shared = log.clone();
        std::thread::spawn(move || {
            let _ = serve(&page, port, asks, &shared);
            shared.lock().unwrap().gone = true;
        });
        let mut dev = Dev { ask, log, asked: 0, told: 0 };
        for part in ["Runtime", "Log", "Network", "Page"] {
            dev.ask(&format!("{part}.enable"), json!({}))?;
        }
        Ok(dev)
    }

    fn ask(&mut self, method: &str, params: Value) -> Res<Value> {
        self.asked += 1;
        let id = self.asked;
        let _ = self.ask.send(json!({"id": id, "method": method, "params": params}).to_string());
        let end = Instant::now() + Duration::from_secs(30);
        loop {
            {
                let mut log = self.log.lock().unwrap();
                if let Some(mut answer) = log.answers.remove(&id) {
                    return match answer["error"]["message"].as_str() {
                        Some(why) => refuse(why),
                        None => Ok(answer["result"].take()),
                    };
                }
                if log.gone {
                    return refuse("The developer tools of that window are closed. Open the page again.");
                }
            }
            if Instant::now() > end {
                return refuse("The page did not answer within 30 s.");
            }
            win::pause(0.01)?;
        }
    }

    pub fn go(&mut self, page: &str) -> Res<()> {
        let answer = self.ask("Page.navigate", json!({"url": page}))?;
        match answer["errorText"].as_str() {
            Some(why) => refuse(format!("{page} did not load: {why}")),
            None => Ok(()),
        }
    }

    pub fn js(&mut self, code: &str) -> Res<Value> {
        let how = json!({"expression": code, "awaitPromise": true, "returnByValue": true, "replMode": true, "userGesture": true});
        let mut answer = self.ask("Runtime.evaluate", how)?;
        let wrong = &answer["exceptionDetails"];
        if !wrong.is_null() {
            let why = wrong["exception"]["description"].as_str().map_or_else(|| printed(&wrong["exception"]), String::from);
            return Err(No::Refused(cut(&why, 600)));
        }
        let result = &mut answer["result"];
        Ok(if result["value"].is_null() && result["type"] != "undefined" && result["subtype"] != "null" {
            printed(result).into()
        } else {
            result["value"].take()
        })
    }

    /// Errors since the last time, for the end of a call.
    pub fn trouble(&mut self) -> Option<String> {
        let log = self.log.lock().unwrap();
        let new: Vec<_> = log.console[self.told.min(log.console.len())..].iter().filter(|line| line.0).collect();
        self.told = log.console.len();
        let first = &new.first()?.1;
        Some(match new.len() {
            1 => format!("Console {first}"),
            n => format!("{n} new console errors, the first: {first}"),
        })
    }

    pub fn show(&mut self, what: &Value) -> Res<String> {
        let number = what.as_u64().or_else(|| what.as_str()?.parse().ok());
        if let Some(n) = number {
            return self.body(n as usize);
        }
        let log = self.log.lock().unwrap();
        let mut lines: Vec<String> = match what.as_str() {
            Some("console") => {
                self.told = log.console.len();
                let mut lines: Vec<(String, u32)> = vec![];
                for (_, text) in &log.console {
                    match lines.last_mut() {
                        Some(last) if last.0 == *text => last.1 += 1,
                        _ => lines.push((text.clone(), 1)),
                    }
                }
                lines.into_iter().map(|(text, n)| if n > 1 { format!("{text} (×{n})") } else { text }).collect()
            }
            Some("network") => {
                let show = |(n, it): (usize, &Request)| {
                    let ended = if it.ended.is_empty() { "still loading" } else { &it.ended };
                    format!("{} {} {}: {ended}", n + 1, it.kind, cut(&it.what, 160))
                };
                log.requests.iter().enumerate().map(show).collect()
            }
            _ => return refuse("devtools takes \"console\", \"network\" or the number of a request."),
        };
        if lines.is_empty() {
            return Ok("Nothing yet.".into());
        }
        if lines.len() > MOST_SHOWN {
            let left = lines.len() - MOST_SHOWN;
            lines.drain(..left);
            lines.insert(0, format!("({left} earlier ones left out)"));
        }
        Ok(lines.join("\n"))
    }

    /// What came back for one request.
    fn body(&mut self, n: usize) -> Res<String> {
        let found = self.log.lock().unwrap().requests.get(n.wrapping_sub(1)).map(|r| (r.id.clone(), format!("{}: {}", r.what, r.ended)));
        let Some((id, head)) = found else { return refuse(format!("There is no request {n}.")) };
        let body = match self.ask("Network.getResponseBody", json!({"requestId": id})) {
            Ok(got) if got["base64Encoded"] == true => "(not text)".into(),
            Ok(got) => cut(got["body"].as_str().unwrap_or_default(), MOST_TEXT),
            Err(why) => format!("No contents: {}", why.text()),
        };
        Ok(format!("{head}\n{body}"))
    }
}
