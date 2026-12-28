//! The optional record of a session: a page with every call, what came back and how the window looked afterwards.
use std::fs::{create_dir_all, File, OpenOptions};
use std::io::Write;
use std::path::PathBuf;

use image::RgbImage;

use crate::{screen, win};

const HEAD: &str = "<!doctype html><meta charset=utf-8><meta name=viewport content='width=device-width'><title>deskhand recording</title>\
<style>:root{color-scheme:light dark}body{font:15px/1.5 system-ui;max-width:60rem;margin:2rem auto;padding:0 1rem}\
section{border-top:1px solid #8886;padding:1rem 0}time{opacity:.7;margin-right:.75rem}\
pre{white-space:pre-wrap;overflow-wrap:anywhere;font:13px/1.5 Consolas,monospace;margin:.5rem 0}\
.failed{border-left:3px solid #c33;padding-left:.75rem}img{max-width:100%;border:1px solid #8886}</style><h1>deskhand recording</h1>\n";

pub struct Record {
    pub folder: PathBuf,
    calls: u32,
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

impl Record {
    pub fn new(parent: PathBuf) -> Record {
        let (date, time) = win::clock();
        // two sessions can start in the same second
        Record { folder: parent.join(format!("{date} {} {}", time.replace(':', "."), std::process::id())), calls: 0 }
    }

    pub fn add(&mut self, what: &str, asked: &str, got: &str, failed: bool, picture: Option<RgbImage>) -> std::io::Result<()> {
        create_dir_all(&self.folder)?;
        let page = self.folder.join("index.html");
        if self.calls == 0 {
            File::create(&page)?.write_all(HEAD.as_bytes())?;
        }
        self.calls += 1;
        let mut shown = String::new();
        if let Some(picture) = picture {
            let name = format!("{:04}.jpg", self.calls);
            std::fs::write(self.folder.join(&name), screen::jpeg(&picture, 75))?;
            shown = format!("<img loading=lazy src={name} alt='The window after this step'>");
        }
        let class = if failed { "failed" } else { "" };
        let (what, asked, got) = (escape(what), escape(asked), escape(got));
        let entry = format!(
            "<section><time>{}</time><b>{what}</b><pre>{asked}</pre><pre class='{class}'>{got}</pre>{shown}</section>\n",
            win::clock().1
        );
        OpenOptions::new().append(true).open(page)?.write_all(entry.as_bytes())
    }
}
