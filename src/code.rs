//! Small scripts for repeated work. A script reaches apps only through the same three doors as Claude, so every limit and
//! approval holds. Nothing in it can start programs, use the network or write files, and the only files it reads are CSV.
use std::cell::RefCell;
use std::fs;
use std::rc::Rc;
use std::sync::atomic::Ordering::SeqCst;
use std::time::{Duration, Instant};

use rhai::serde::{from_dynamic, to_dynamic};
use rhai::{Array, Dynamic, Engine, EvalAltResult, Map, Scope, FLOAT, INT};
use serde_json::{json, Value};

use crate::win::{self, refuse, No, Res};
use crate::{call, js, peek, Args, Desk};

const LONGEST: Duration = Duration::from_secs(600);
const MOST_SAID: usize = 6000;
const BIGGEST_LIST: u64 = 10_000_000;

type Told<T> = Result<T, Box<EvalAltResult>>;

struct Run {
    desk: Desk,
    app: String,
    done: u32, // actions that worked, so Claude knows what not to do again
    said: Vec<String>,
    mouse: Args, // whether its actions may take the mouse, as for act
}

type Shared = Rc<RefCell<Run>>;

fn told<T>(result: Res<T>) -> Told<T> {
    result.map_err(|why| why.text().into())
}

impl Run {
    fn call(&mut self, tool: &str, mut args: Value) -> Told<String> {
        args["app"] = self.app.as_str().into();
        args["picture"] = false.into();
        let args = args.as_object().cloned().unwrap_or_default();
        let reply = call(&mut self.desk, tool, args).unwrap_or_default();
        let text = reply["content"][0]["text"].as_str().unwrap_or_default().to_string();
        if reply["isError"] == true || text.starts_with("Stopped at step") {
            return Err(text.into());
        }
        Ok(text)
    }

    fn act(&mut self, steps: Value) -> Told<String> {
        let mut args = self.mouse.clone();
        args.insert("steps".into(), steps);
        let text = self.call("act", args.into())?;
        self.done += 1;
        Ok(text)
    }
}

/// Every row of a CSV file as an object with the names from its first line.
fn rows(path: &str) -> Res<Array> {
    let path = path.trim();
    if !path.to_lowercase().ends_with(".csv") {
        return refuse("rows reads only .csv files. The first line has the column names.");
    }
    let cannot = |why: String| No::Refused(format!("Cannot read {path}: {why}"));
    if fs::metadata(path).map_err(|e| cannot(e.to_string()))?.len() > BIGGEST_LIST {
        return Err(cannot("it is larger than 10 MB".into()));
    }
    let bytes = fs::read(path).map_err(|e| cannot(e.to_string()))?;
    let text = String::from_utf8(bytes).map_err(|_| cannot("it is not UTF-8. Save it as CSV UTF-8".into()))?;
    let text = text.trim_start_matches('\u{feff}');
    let first = text.lines().next().unwrap_or_default();
    // Excel separates with ; or a tab in countries that write 1,5
    let between = [',', ';', '\t'].into_iter().max_by_key(|&c| (first.matches(c).count(), c == ',')).unwrap_or(',');
    let mut reader = csv::ReaderBuilder::new().delimiter(between as u8).from_reader(text.as_bytes());
    let names = reader.headers().map_err(|e| cannot(e.to_string()))?.clone();
    reader.records().map(|row| {
        let row = row.map_err(|e| cannot(e.to_string()))?;
        Ok(names.iter().zip(row.iter()).map(|(n, v)| (n.trim().into(), v.to_string().into())).collect::<Map>().into())
    }).collect()
}

/// The first number in a text: "1,204 kg" is 1204, "12,50 ILS" is 12.5, "1.204,50" is 1204.5. A single comma or point
/// before exactly three digits can mean both, so it counts the way English writes it.
fn number(text: &str) -> Res<Dynamic> {
    let none = || No::Refused(format!("There is no number in \"{text}\"."));
    let from = text.find(|c: char| c.is_ascii_digit()).ok_or_else(none)?;
    let rest = &text[from..];
    let part = &rest[..rest.find(|c: char| !c.is_ascii_digit() && !matches!(c, '.' | ',' | '\'' | '\u{a0}' | '\u{202f}')).unwrap_or(rest.len())];
    let part = part.trim_end_matches(|c: char| !c.is_ascii_digit());
    let (points, commas) = (part.matches('.').count(), part.matches(',').count());
    let behind = |c| part.rsplit(c).next().map_or(0, str::len);
    let decimal = match (points, commas) {
        (0, 1) if behind(',') != 3 => Some(','),
        (1, 0) => Some('.'),
        (0, _) | (_, 0) => None,
        _ => part.rfind(['.', ',']).and_then(|at| part[at..].chars().next()),
    };
    let digits: String = part.chars().filter_map(|c| if Some(c) == decimal { Some('.') } else { c.is_ascii_digit().then_some(c) }).collect();
    let digits = if text[..from].ends_with(['-', '\u{2212}']) { format!("-{digits}") } else { digits };
    if let Ok(whole) = digits.parse::<INT>() {
        return Ok(whole.into());
    }
    digits.parse::<FLOAT>().map(Dynamic::from).map_err(|_| none())
}

/// A target or text as the steps take it. Numbers from a calculation come as 3.0, which people write as 3.
fn plain(value: &Dynamic) -> Told<Value> {
    if let Ok(number) = value.as_float() {
        if number.fract() == 0.0 && number.abs() < 1e15 {
            return Ok((number as i64).into());
        }
    }
    from_dynamic(value)
}

fn say(value: &Dynamic) -> String {
    if value.is_map() || value.is_array() {
        return from_dynamic::<Value>(value).map_or_else(|_| value.to_string(), |v| v.to_string());
    }
    value.to_string()
}

fn engine(run: &Shared) -> Engine {
    let mut engine = Engine::new();
    engine.disable_symbol("eval");
    engine.set_max_string_size(2_000_000);
    engine.set_max_array_size(100_000);
    engine.set_max_map_size(10_000);
    engine.set_max_expr_depths(200, 200);
    let end = Instant::now() + LONGEST;
    engine.on_progress(move |_| {
        if win::STOP.load(SeqCst) {
            Some("Cancelled by the user.".into())
        } else if Instant::now() > end {
            Some("That took 10 minutes, the longest a script may run.".into())
        } else {
            None
        }
    });
    engine.on_print({
        let run = run.clone();
        move |text| run.borrow_mut().said.push(text.into())
    });

    // act, and a short form for each kind of step
    let with = |work: fn(&mut Run, Value) -> Told<String>| {
        let run = run.clone();
        move |value: Dynamic| work(&mut run.borrow_mut(), plain(&value)?)
    };
    engine.register_fn("act", with(|run, steps| run.act(steps)));
    engine.register_fn("click", with(|run, on| run.act(json!([{"click": on}]))));
    engine.register_fn("double_click", with(|run, on| run.act(json!([{"double_click": on}]))));
    engine.register_fn("right_click", with(|run, on| run.act(json!([{"right_click": on}]))));
    engine.register_fn("key", with(|run, keys| run.act(json!([{"key": keys}]))));
    engine.register_fn("scroll", with(|run, by| run.act(json!([{"scroll": by}]))));
    engine.register_fn("wait", with(|run, what| run.act(json!([{"wait": what}]))));
    engine.register_fn("open", with(|run, page| run.act(json!([{"open": page}]))));
    engine.register_fn("find", with(|run, text| {
        let text = run.call("look", json!({"find": text}))?;
        Ok(text.split_once('\n').map_or("", |(_, found)| found).into()) // the first line is the title
    }));
    engine.register_fn("devtools", with(|run, what| run.call("look", json!({"devtools": what}))));
    engine.register_fn("fill", {
        let run = run.clone();
        move |on: Dynamic, text: Dynamic| -> Told<String> {
            run.borrow_mut().act(json!([{"type": say(&text), "in": plain(&on)?, "replace": true}]))
        }
    });
    let own = run.clone();
    engine.register_fn("close", move || own.borrow_mut().act(json!([{"close": true}])));
    let own = run.clone();
    engine.register_fn("look", move || own.borrow_mut().call("look", json!({})));
    let own = run.clone();
    engine.register_fn("shows", move |text: &str| -> Told<bool> {
        let run = &mut *own.borrow_mut();
        told(peek(&mut run.desk, &run.app, |screen| Ok(screen.shows(text))))
    });
    let own = run.clone();
    engine.register_fn("value", move |on: Dynamic| -> Told<String> {
        let (run, on) = (&mut *own.borrow_mut(), plain(&on)?);
        told(peek(&mut run.desk, &run.app, |screen| screen.value(&on)))
    });
    let own = run.clone();
    engine.register_fn("use_app", move |name: &str| -> Told<()> {
        let mut run = own.borrow_mut();
        told(run.desk.known(name))?;
        run.app = name.into();
        Ok(())
    });
    let own = run.clone();
    engine.register_fn("js", move |code: &str| -> Told<Dynamic> {
        let run = &mut *own.borrow_mut();
        let got = told(js(&mut run.desk, &run.app, code))?;
        run.done += 1;
        to_dynamic(got)
    });
    engine.register_fn("rows", |path: &str| told(rows(path)));
    engine.register_fn("number", |text: &str| told(number(text)));
    engine
}

/// Runs a script and gives back what it printed and returned.
pub fn run(desk: &mut Desk, args: Args) -> Res<String> {
    let text = |name: &str| args.get(name).and_then(Value::as_str).unwrap_or_default().to_string();
    let (app, code) = (text("app"), text("code"));
    let mouse = ["real", "interrupt"].iter().filter_map(|&name| Some((name.to_string(), args.get(name)?.clone()))).collect();
    desk.known(&app)?;
    // The engine keeps its functions for longer than a borrow, so the desk moves in here and back out afterwards. If that
    // ever failed, what is left behind has no approvals.
    let mut mine = std::mem::replace(desk, Desk::empty());
    mine.script = true;
    let shared = Rc::new(RefCell::new(Run { desk: mine, app, done: 0, said: vec![], mouse }));
    let engine = engine(&shared);
    let mut scope = Scope::new();
    if let Some(input) = args.get("input") {
        scope.push_dynamic("input", to_dynamic(input).unwrap_or_default());
    }
    let result = engine.eval_with_scope::<Dynamic>(&mut scope, &code);
    drop((engine, scope));
    let mut run = Rc::into_inner(shared).expect("only the engine shared it").into_inner();
    let mut said = std::mem::take(&mut run.said);
    let actions = format!("{} action{}", run.done, if run.done == 1 { "" } else { "s" });
    *desk = run.desk;
    desk.script = false;
    let failed = match result {
        Ok(value) => {
            if !value.is_unit() {
                said.push(say(&value));
            }
            said.push(format!("Done, {actions}."));
            false
        }
        Err(why) => {
            let line = why.position().line().map_or(String::new(), |n| format!(" in line {n}"));
            let why = match why.unwrap_inner() {
                EvalAltResult::ErrorTerminated(reason, _) => reason.to_string(),
                other => {
                    let text = other.to_string();
                    let text = text.split(" (line ").next().unwrap_or_default();
                    text.trim_start_matches("Runtime error: ").into()
                }
            };
            said.push(format!("Stopped{line} after {actions} that worked: {why}"));
            true
        }
    };
    let last = said.pop().unwrap_or_default();
    let mut text = said.join("\n");
    if text.chars().count() > MOST_SAID {
        text = format!("{}\n(cut, print less)", text.chars().take(MOST_SAID).collect::<String>());
    }
    let text = [text, last].into_iter().filter(|part| !part.is_empty()).collect::<Vec<_>>().join("\n");
    if failed { refuse(text) } else { Ok(text) }
}
