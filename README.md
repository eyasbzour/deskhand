# deskhand

deskhand lets Claude Code see and use the apps on your Windows PC while you keep working. It reads what is on screen as short text instead of screenshots, and it works in windows that stay behind yours.

On the same four jobs it added 5,460 tokens to the conversation. [Windows-MCP](https://github.com/CursorTouch/Windows-MCP) added 71,454, about 13 times as many.

![Claude Code asks before deskhand uses an app](docs/approval.png)

## Install

You need Windows 11 and [Claude Code](https://code.claude.com). Type this in Claude Code:

```
/plugin install deskhand --marketplace eyasbzour/deskhand
```

The program is included, so there is nothing to build. Then ask for something, such as "add up these numbers in Calculator".

## What Claude sees

One call does several steps and returns only what changed:

```
act  app: Order form
     steps: [{"type": "Two boxes, please", "in": "Notes", "replace": true}, {"click": "Tick me"}]

All 2 steps done.
changed: Tick me (off) → 4 Tick me (on) | 5 Notes = "Two boxes, please"
```

Every element keeps its number while the window is open, so Claude looks once and then acts. It gets a picture only when it asks for one, or when something changed that text cannot describe, such as a drawing.

## Scripts for repeated work

For a job that repeats, such as entering a list row by row, Claude can write one short script instead of making a call for every row:

```
run  app: Google Chrome
     code: for r in rows("C:/lists/stock.csv") {
             fill("Name", r.name); fill("Price", r.price); fill("Kind", r.kind);
             click("Save item");
           }
           find("saved")
```

With a 20-row list, entering the rows into a web form this way added 4,221 tokens to the conversation on average. Without scripts it was 9,821. Single runs vary a lot: 2,039 to 6,222 tokens with scripts and 3,941 to 15,645 without. The average price was $0.0025 instead of $0.0049. Scripts took longer, 75 seconds on average instead of 52. Describing the script tool to Claude costs 533 tokens once per conversation.

This was measured with Haiku 5.5 on 29 December 2026, with 6 runs using scripts and 5 without. Every row was right in all of them. A sixth run without scripts is left out, because its browser window was slow from the start and it hit the time limit after 7 rows.

A script can only do what Claude could also do step by step, in the apps you approved, and it stops at the first error. It cannot start programs, use the network by itself or write files. The only files it reads are CSV files. It reads them directly, so rules that keep Claude Code from reading a file do not apply to a CSV file there.

## Web pages

Claude opens a page in its own browser window behind yours. There it can click, fill in forms, choose from dropdown lists, right-click and draw, all without your mouse.

Chrome's developer tools work too: JavaScript, the console and network requests. Chrome only allows this in a separate profile, so those pages open in a browser where you are not signed in to anything.

## Token savings compared with Windows-MCP

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/tokens-dark.png">
  <img src="docs/tokens-light.png" alt="Tokens per job for deskhand and Windows-MCP. The numbers are in the table below.">
</picture>

| Job | deskhand 0.3.0 | Windows-MCP 0.9.1 |
| --- | --- | --- |
| Work out a sum in Calculator | 895 tokens, 9 s | 10,060 tokens, 31 s |
| Fill in a form | 1,200 tokens, 8 s | 26,729 tokens, 41 s |
| Read a setting in Character Map | 453 tokens, 4 s | 16,745 tokens, 20 s |
| Resize the canvas in Paint | 2,912 tokens, 9 s | 17,920 tokens, 37 s |
| All four | 5,460 tokens, 31 s | 71,454 tokens, 129 s |
| Price of all four on Haiku 5.5 | $0.0041 | $0.0262 |
| Done correctly | 5 of 5 | 6 of 7 |
| Tool descriptions, read once per conversation | 2,754 tokens in 0.4.0 | 7,889 tokens |

That is 92% fewer tokens, in about a quarter of the time.

How this was measured: Claude Haiku 5.5 did each job through the Claude Code command line on one PC, on 27 and 28 December 2026. A separate program checked every result. The numbers are averages of one to three runs per job, so small differences mean nothing. Runs that another program disturbed are left out. One of those was a Calculator run in which Windows-MCP used 5,575 tokens, about half of the number in the table. Windows-MCP ran without its shell, file, registry and web scraping tools, which would have made its descriptions longer. For the test, a fixed list of apps answered deskhand's approval question. I built deskhand with jobs like these in mind, and the form is a test window from this repository. Browsers and drawing were not compared.

## Features compared

| | deskhand | Windows-MCP |
| --- | --- | --- |
| Works while you use the PC | Yes, and borrows the mouse or keyboard for some steps | No, it uses the real mouse and the window in front |
| Asks you before using an app | Yes, for every app, and you can switch it off | No |
| Returns after an action | What changed on screen | A short text. The screen is read separately |
| Browsers | Opens pages in its own window, clicks, fills in forms, draws | Reads page content, clicks with the mouse |
| Browser developer tools | Yes, in Chrome | No |
| Repeated work | Scripts, for example one run per row of a list | Several boxes or items in one call |
| Clipboard | Yes | Yes |
| Records what Claude did | Optional, as a page with pictures | No |
| Shell, files, registry | Left to Claude Code, which already has them | Yes |
| Windows versions | 11, tested on one PC | 10 and 11 |
| Sends usage statistics | No | Yes, unless you switch it off |

## Settings

Type `/config` in Claude Code and look for deskhand.

"Ask before using an app" is on by default. When it is off, Claude can use any app at once. That includes your browser, with the accounts you are signed in to, and the clipboard.

"Record what Claude does" is off by default. It saves every step as a web page on your PC, with a picture of the window. The page includes what Claude typed, but never what it read from the clipboard. Nothing is deleted by itself.

<img src="docs/recording.png" width="520" alt="A recording page with two steps, each with a picture of the window">

## What stays closed

These limits stay in place when asking is off:

- Password managers and Windows Security are never available.
- A browser's own settings, saved passwords and extensions are never available.
- Terminals, the Claude app and claude.ai are view only, because a click there could approve something Claude asked for.
- Claude cannot type into password boxes.
- Text that a password manager copied is not read from the clipboard.

Before it opens an app or borrows the mouse or keyboard, deskhand waits until you pause. While a full-screen app or game is in front, it does neither, unless that is the app Claude should use.

## Known limits

- Hovering and most keyboard shortcuts need the real mouse or keyboard. So does dragging, except on a drawing area or slider of a web page, and a right-click in some desktop apps. deskhand waits until you pause, borrows them for a moment and gives them back.
- While it works in a browser window it opened itself, one pixel of that window lies on top of your screen. Browsers stop updating a page that is completely covered.
- While you are in a full-screen app or the PC is locked, web pages that are covered do not react, and deskhand says so. Desktop apps that are already open do work while the PC is locked. deskhand cannot unlock it.
- Now and then a browser window is slow from the moment it opens. In one of 12 test runs each row of a form took 20 seconds instead of 2. The cause is not known yet. Closing the window and opening the page again gives you a new one.
- The steps that borrow your mouse or keyboard were last tested in version 0.2.0. The tests that run in the background all pass in 0.4.0.
- Only Chrome was tested for web pages. In Word, opening, reading and clicking work, but typing is untested. Electron apps, screen scaling other than 100% and apps running as administrator are untested.

## Build and test

```
python build.py
python check.py
python check.py hands
```

`build.py` needs Rust and the `ziglang` Python package. The comment at the top of the file says how to install Rust. `check.py` needs Pillow, runs in the background and uses a test window and a Chrome profile of its own. With `hands` it also borrows your mouse for a few seconds.

## License

MIT. Parts are based on Windows-MCP and Cua Driver, see [THIRD-PARTY.md](THIRD-PARTY.md).
