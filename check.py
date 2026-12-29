"""Self-test. Drives the real server against a small window of its own, never against the user's apps.

python check.py          background only: nobody at the PC notices. Uses Chrome with a new, empty profile, not the user's,
                         and never Edge, which signs a new profile in to the user's Microsoft account by itself.
python check.py web      only the parts named: protocol, looking, acting, typing, web, scripts
python check.py hands    also borrows the real mouse and keyboard for a few seconds
"""
import base64
import ctypes
import http.server
import io
import json
import msvcrt
import os
import queue
import re
import shutil
import struct
import subprocess
import sys
import tempfile
import threading
import time
import urllib.parse

from PIL import Image

HERE = os.path.dirname(os.path.abspath(__file__))
HANDS = "hands" in sys.argv[1:]
GREEN = 12, 200, 99
SOURCE = r"""
using System; using System.Drawing; using System.Runtime.InteropServices; using System.Text; using System.Windows.Forms;
class Check : Form {
  #pragma warning disable 649
  struct Pos { public IntPtr hwnd, after; public int x, y, cx, cy, flags; }
  static bool hands;
  protected override bool ShowWithoutActivation { get { return true; } }
  protected override void WndProc(ref Message m) {
    if (m.Msg == 0x46 && !hands) {  // stay behind every other window
      var p = (Pos)Marshal.PtrToStructure(m.LParam, typeof(Pos));
      p.after = (IntPtr)1; p.flags = (p.flags & ~4) | 0x10;
      Marshal.StructureToPtr(p, m.LParam, false);
    }
    base.WndProc(ref m);
  }
  static void Say(string s) { Console.Out.WriteLine(s); Console.Out.Flush(); }
  T Put<T>(T c, int x, int y, int w, int h, string name) where T : Control {
    c.SetBounds(x, y, w, h); c.AccessibleName = name; Controls.Add(c); return c;
  }
  Check() {
    Text = "deskhand check"; ClientSize = new Size(620, 430);
    var pad = Put(new PictureBox(), 350, 40, 260, 375, "");
    var art = new Bitmap(260, 375); var pen = Graphics.FromImage(art); pen.Clear(Color.FromArgb(12, 200, 99)); pad.Image = art;
    Put(new Button { Text = "Press me" }, 10, 40, 80, 30, "Press me").Click += (s, e) => Say("click");
    Put(new Button { Text = "Greyed" , Enabled = false }, 95, 40, 70, 30, "Greyed");
    Put(new Button { Text = "Draw" }, 170, 40, 60, 30, "Draw").Click += (s, e) => { pen.FillEllipse(Brushes.Black, 100, 150, 60, 60); pad.Invalidate(); };
    var tick = Put(new CheckBox { Text = "Tick me" }, 240, 40, 100, 30, "Tick me");
    tick.CheckedChanged += (s, e) => Say("tick " + tick.Checked);
    var notes = Put(new TextBox { Multiline = true, Text = "old" }, 10, 80, 320, 90, "Notes");
    notes.TextChanged += (s, e) => Say("text " + Convert.ToBase64String(Encoding.UTF8.GetBytes(notes.Text)));
    Put(new TextBox { UseSystemPasswordChar = true, Text = "hunter2" }, 10, 180, 150, 25, "Secret");
    Put(new TextBox { ReadOnly = true, Text = "fixed" }, 240, 180, 90, 25, "Fixed").TextChanged += (s, e) => Say("FIXED CHANGED");
    new ToolTip().SetToolTip(Controls[1], "Presses it");
    Put(new Button { Text = "Send" }, 170, 180, 60, 25, "Send (Ctrl+G)").Click += (s, e) => Say("send");
    var bar = new MainMenu(); var tools = bar.MenuItems.Add("Tools"); Menu = bar;
    tools.MenuItems.Add(new MenuItem("Export", (s, e) => Say("export"), Shortcut.CtrlE));
    tools.MenuItems.Add(new MenuItem("Erase", (s, e) => Say("erase"), Shortcut.CtrlD) { Enabled = false });
    var list = Put(new ListView { View = View.Details, MultiSelect = false }, 10, 215, 320, 200, "Things");
    list.Columns.Add("Name", 200); for (int i = 0; i < 60; i++) list.Items.Add("thing " + i);
    list.SelectedIndexChanged += (s, e) => { if (list.SelectedItems.Count > 0) Say("select " + list.SelectedItems[0].Text); };
    list.ItemActivate += (s, e) => Say("open " + list.SelectedItems[0].Text);
    pad.MouseDown += (s, e) => Say("down " + e.Button + " " + e.X + "," + e.Y + " " + e.Clicks + " " + ModifierKeys);
    pad.MouseMove += (s, e) => { if (e.Button != 0) { Say("move " + e.X + "," + e.Y); pen.FillEllipse(Brushes.Black, e.X - 3, e.Y - 3, 6, 6); pad.Invalidate(); } };
    pad.MouseUp += (s, e) => Say("up " + e.X + "," + e.Y);
    var menu = new MenuStrip(); var file = new ToolStripMenuItem("File"); menu.Items.Add(file); Controls.Add(menu);
    file.DropDownItems.Add("Say hi", null, (s, e) => Say("hi"));
    KeyPreview = true; KeyDown += (s, e) => { if (e.Control && e.KeyCode != Keys.ControlKey) Say("key " + e.KeyData); };
  }
  [STAThread] static void Main(string[] a) { hands = a.Length > 0; Application.EnableVisualStyles(); Application.Run(new Check()); }
}
"""


class Pipe:
    """A program whose output lines arrive in a queue."""

    def __init__(self, *command, **options):
        self.process = subprocess.Popen(command, stdin=subprocess.PIPE, stdout=subprocess.PIPE, **options)
        self.lines = queue.Queue()
        threading.Thread(target=lambda: [self.lines.put(x.decode().rstrip("\r\n")) for x in self.process.stdout], daemon=True).start()

    def drain(self, wait=0.15):
        time.sleep(wait)
        return [self.lines.get() for _ in range(self.lines.qsize())]


class Server(Pipe):
    """An MCP server spoken to directly."""
    number = 0

    def send(self, method, notify=False, **params):
        self.number += not notify
        message = {"jsonrpc": "2.0", "method": method, "params": params, **({} if notify else {"id": self.number})}
        self.process.stdin.write(json.dumps(message).encode() + b"\n")
        self.process.stdin.flush()

    def ask(self, method, **params):
        self.send(method, **params)
        return json.loads(self.lines.get(timeout=60))

    def tool(self, name, **arguments):
        """(text, picture or None)"""
        content = self.ask("tools/call", name=name, arguments=arguments)["result"]["content"]
        text = "\n".join(c["text"] for c in content if c["type"] == "text")
        shot = next((c["data"] for c in content if c["type"] == "image"), None)
        return text, shot and Image.open(io.BytesIO(base64.b64decode(shot))).convert("RGB")


def front():
    return ctypes.windll.user32.GetForegroundWindow()


def title(hwnd):
    text = ctypes.create_unicode_buffer(200)
    ctypes.windll.user32.GetWindowTextW(hwnd, text, 200)
    return text.value


def cursor():
    at = (ctypes.c_long * 2)()
    ctypes.windll.user32.GetCursorPos(at)
    return tuple(at)


def fullscreen():
    state = ctypes.c_int()
    ctypes.windll.shell32.SHQueryUserNotificationState(ctypes.byref(state))
    return state.value in (2, 3, 4)


failures = 0


def locked():
    """Windows numbers it the other way round than one would think: 0 is locked."""
    data, size = ctypes.c_void_p(), ctypes.c_ulong()
    ctypes.windll.wtsapi32.WTSQuerySessionInformationW(None, -1, 25, ctypes.byref(data), ctypes.byref(size))
    flags = struct.unpack("<5i", ctypes.string_at(data, 20))[4]
    ctypes.windll.wtsapi32.WTSFreeMemory(data)
    return flags == 0


def expect(what, good, detail=""):
    global failures
    failures += not good
    print(("PASS  " if good else "FAIL  ") + what + ("" if good else f"\n      {detail}"), flush=True)


def number(listing, name):
    """The number in front of a listed name."""
    return int(re.search(rf"(\d+) {re.escape(name)}(?=[ ;]|$)", listing, re.M)[1])


def texts(said):
    return [base64.b64decode(x[5:]).decode() for x in said if x.startswith("text ")]


def actor(desk, window, app, **always):
    def act(*steps, **options):
        text, shot = desk.tool("act", app=app, steps=list(steps), **{**always, **options})
        return text, shot, window.drain()
    window.drain()
    return act


def looking(desk, window, app):
    listing, shot = desk.tool("look", app=app)
    expect("lists the window behind others", all(n in listing for n in ("Press me", "Greyed (grey)", "Tick me (off)", 'Notes = "old"', "thing 3")), listing)
    expect("sends no picture nobody needs", shot is None)
    expect("does not show the password", "hunter2" not in listing and "Secret (password)" in listing, listing)
    _, shot = desk.tool("look", app=app, picture=True)
    expect("sends a picture when asked", shot and shot.getpixel((shot.width - 100, shot.height - 60)) == GREEN, shot and shot.size)
    text, zoom = desk.tool("look", app=app, region=[0, 0, 200, 100])
    expect("zooms", zoom.size == (600, 300) and len(text) < 90, (zoom.size, text))
    act = actor(desk, window, app)
    text, shot, _ = act({"click": "Draw"})
    expect("shows a drawing as a small picture", shot and shot.width < 300 and "Changed area" in text, (text, shot and shot.size))
    text, _, said = act({"click": [55, 105]})
    expect("clicks by coordinates", said == ["click"], (said, text))
    text, _, said = act({"scroll": 1})
    expect("scrolls and reports the new items", "Scrolled to" in text and "thing 14" in text, text)
    text, _, said = act({"click": "thing 55"})
    expect("scrolls to an item further down by itself", said == ["select thing 55"], (said, text))
    again, _ = desk.tool("look", app=app)
    expect("numbers stay the same", all(number(again, n) == number(listing, n) for n in ("Press me", "Tick me", "Notes", "Draw")), again)


def acting(desk, window, app):
    act = actor(desk, window, app)
    text, shot, said = act({"click": "Press me"}, {"click": "Tick me"})
    expect("clicks by name, twice in one call, without a look first", said == ["click", "tick True"], (said, text))
    expect("reports only what changed", "Tick me (off) → " in text and "Greyed" not in text and len(text) < 80 and not shot, text)
    press = str(number(desk.tool("look", app=app)[0], "Press me"))
    began = time.time()
    text, _, said = act({"click": press}, {"click": press}, {"click": press})
    expect("takes a number written as text without a long wait", said == ["click"] * 3 and time.time() - began < 5, (time.time() - began, said, text))
    text, _ = desk.tool("act", app=app, steps='[{"click": "Tick me"}]', wait=0.1)
    expect("understands steps sent as text, and one outside the list", "All 2 steps done" in text and window.drain() == ["tick False"], text)
    listing, _ = desk.tool("look", app=app)
    text, _, said = act({"click": number(listing, "Press me")})
    expect("clicks by number, and says when nothing changed", said == ["click"] and "Nothing changed" in text, (said, text))
    text, _, said = act({"click": "Greyed"}, {"click": "Press me"})
    expect("stops at a greyed-out button", "Stopped at step 1 of 2" in text and not said, text)
    text, _, said = act({"click": "thing 3"})
    expect("selects a list item", said == ["select thing 3"] and "(selected)" in text, (said, text))
    text, _, said = act({"double_click": "thing 3"}, real=False)
    expect("never takes the mouse when told not to", "real false" in text and not said, (said, text))
    text, _, said = act({"click": "Pres me"})
    expect("suggests a name after a typo", "Press me" in text and "Stopped" in text and not said, text)
    text, _, said = act({"click": "thing 3"}, {"key": "down"}, real=False)
    expect("never sends keys to a list in the background", "real false" in text and "select thing 0" not in said, (said, text))
    text, _, said = act({"key": "ctrl+e"}, {"key": "ctrl+g"}, real=False)
    expect("finds a shortcut in the menu and on a button, without the keyboard", said == ["export", "send"], (said, text))
    text, _, said = act({"key": "ctrl+d"}, real=False)
    expect("does not use a greyed-out menu entry", "real false" in text and not said, (said, text))
    if fullscreen():
        text, _, said = act({"key": "ctrl+a"})
        expect("leaves a full-screen app alone", "full-screen" in text and not said, text)


def typing(desk, window, app):
    act = actor(desk, window, app)
    text, _, said = act({"type": "x"})
    expect("does not guess between several text boxes", "Stopped" in text and "Notes" in text and not said, text)
    text, _, said = act({"click": "Notes"}, {"type": " new"})
    expect("clicking a box says where to type, without the mouse", texts(said)[-1:] == ["old new"] and "old new" in text, (said, text))
    words = "مرحبا, line one\nline two 🙂 \"quoted\" 100%"
    text, _, said = act({"type": words, "in": "Notes", "replace": True})
    expect("types Arabic, emoji and new lines", texts(said)[-1:] == [words.replace("\n", "\r\n")], (said, text))
    text, _, said = act({"key": "ctrl+a delete", "in": "Notes"}, {"type": "again"}, real=False)
    expect("empties a box with keys, without the keyboard", texts(said) == ["", "again"], (texts(said), text))
    text, _, said = act({"type": " " + "x" * 200 + " the end", "in": "Notes"})
    expect("adds text and shows the new part", texts(said)[-1:] and texts(said)[-1].endswith("the end") and "xxx" in text and len(text) < 260, text)
    for what, name in (("password", "Secret"), ("read-only box", "Fixed")):
        text, _, said = act({"type": "x", "in": name})
        expect(f"refuses to type into a {what}", "Stopped" in text and not said, text)
    text, _ = desk.tool("look", app=app, find="the end")
    expect("finds text and gives all of it", "Notes" in text and text.count("x") > 190, text)
    desk.send("tools/call", name="act", arguments={"app": app, "steps": [{"wait": 20}]})
    time.sleep(0.8)
    start = time.monotonic()
    desk.send("notifications/cancelled", notify=True, requestId=desk.number)
    json.loads(desk.lines.get(timeout=30))
    expect("cancelling stops a running call", time.monotonic() - start < 3, time.monotonic() - start)
    expect("works again after a cancel", "Press me" in desk.tool("look", app=app)[0])


def protocol(desk, window, app):
    expect("answers the handshake", desk.ask("initialize")["result"]["serverInfo"]["name"] == "deskhand")
    expect("survives an unknown method", desk.ask("server/discover")["error"]["code"] == -32601)
    flagged = [t["name"] for t in desk.ask("tools/list")["result"]["tools"]
               if t.get("_meta", {}).get("anthropic/requiresUserInteraction") is True]
    expect("only access requests always ask the user", flagged == ["request_access"], flagged)
    text, _ = desk.tool("request_access", apps=["No Such App"], reason="test")
    expect("approves by exact name only", "No app is called No Such App" in text, text)
    with tempfile.TemporaryDirectory() as folder:
        free = Server(os.path.join(HERE, "bin", "deskhand.exe"),
                      env={**os.environ, "DESKHAND_ASK": "false", "DESKHAND_RECORD": "true", "CLAUDE_PLUGIN_DATA": folder})
        names = [t["name"] for t in free.ask("tools/list")["result"]["tools"]]
        text, _ = free.tool("act", app=app, steps=[{"type": "<b>&", "in": "Notes", "replace": True}])
        expect("asks for nothing when the user switched that off", names == ["look", "act", "run"] and "<b>&" in text, (names, text))
        text, _ = free.tool("look", app="Windows Security")
        expect("keeps password apps closed even then", "never available" in text, text)
        free.process.stdin.close()
        free.process.wait(10)
        pages = [os.path.join(at, name) for at, _, found in os.walk(folder) for name in found]
        page = next((open(x, encoding="utf-8").read() for x in pages if x.endswith(".html")), "")
        expect("records steps with a picture, and shows typed text as text", page.count("<section>") == 2 and "&lt;b&gt;&amp;" in page
               and "<b>&" not in page and any(x.endswith(".jpg") for x in pages), (pages, page[-600:]))
    expect("records nothing by default", not desk.tool("look")[0].count("recorded"))


def hands(desk, window, app):
    """Needs a moment without the user's hands on the mouse, like the real thing."""
    _, shot = desk.tool("look", app=app, picture=True)
    x = next(x for x in range(shot.width) if shot.getpixel((x, shot.height - 60)) == GREEN) + 40
    act, had, spot = actor(desk, window, app), front(), cursor()
    text, shot, said = act({"drag": [[x, 100], [x + 100, 160], [x, 220]]})
    said = [s for s in said if s[:2] in ("do", "mo", "up")]
    points = [tuple(int(n) for n in s.split(" ")[2 if s[0] == "d" else 1].split(",")) for s in said]
    moved = [(p[0] - points[0][0], p[1] - points[0][1]) for p in points]
    expect("drags along a path, pixel for pixel", said and said[0].startswith("down Left") and said[-1].startswith("up")
           and (100, 60) in moved and moved[-1] == (0, 120) and len(moved) > 30, (text, said[:3], moved[-3:]))
    expect("shows the drawing", shot and "Changed area" in text, text)
    expect("gives focus and cursor back", (front(), cursor()) == (had, spot), (front(), had, cursor(), spot))
    text, _, said = act({"right_click": [x, 100]}, {"click": [x, 100], "hold": "ctrl"}, {"double_click": [x, 100]})
    said = [(s.split(" ")[1], *s.split(" ")[3:]) for s in said if s.startswith("down")]
    expect("right-click, ctrl+click and double-click", said == [("Right", "1", "None"), ("Left", "1", "Control"),
                                                                ("Left", "1", "None"), ("Left", "2", "None")], (said, text))
    words = "typed للتجربة 🙂 & \"done\""
    text, _, said = act({"type": words, "in": "Notes", "replace": True}, {"key": "ctrl+shift+k"}, real=True)
    expect("types with the real keyboard", texts(said)[-1:] == [words], (texts(said)[-1:], text))
    expect("presses shortcuts", "key K, Shift, Control" in said, said[-3:])
    text, _, said = act({"type": "gone soon", "in": "Notes", "replace": True}, {"key": "shift+home delete"})
    expect("borrows the keyboard only for the step that needs it, in the right box", texts(said)[-1:] == [""], (texts(said)[-2:], text))
    text, _, said = act({"hover": "Press me"})
    expect("shows a tooltip by hovering", "Presses it" in text and not said, (said, text))
    text, _, said = act({"double_click": "thing 3"})
    expect("opens a classic list item", "open thing 3" in said, (said, text))
    text, _, said = act({"click": "File"}, {"click": "Say hi"})
    expect("opens a menu and chooses from it in one call", "hi" in said, (said, text))
    expect("gives focus back every time", front() == had, (front(), had))


PAGE = """<!doctype html><title>Desk test</title><h1>Orders</h1><p>There are 3 open orders.</p>
<a href=/two style="background:#d0f">Go to page two</a> <a href=chrome://settings>x</a>
<form onsubmit="event.preventDefault();say('sent '+n.value+' '+s.value+' '+t.checked)"><label>Name <input id=n></label>
<label>Password <input type=password value=hunter2></label><label><input id=t type=checkbox>Express</label>
<label>Size <select id=s><option>Small<option>Medium<option>Large</select></label><button>Send order</button></form>
<canvas id=c width=300 height=100 style="background:#0cc863;display:block"></canvas><b id=m>Own menu</b>
<p id=o>nothing yet</p><div style=height:3000px></div><button onclick="say('bottom')">Very bottom</button>
<script>function say(x){o.textContent=x;fetch('/say?'+encodeURIComponent(x))}
let far=0;c.onmousemove=e=>{far+=e.buttons};c.onmouseup=e=>{say('drew '+e.offsetX+','+e.offsetY+(far>9?' in steps':'')+(e.ctrlKey?' ctrl':''));far=0}
m.oncontextmenu=e=>{e.preventDefault();say('own menu')}
s.onchange=()=>{if(s.value=='Medium')missingThing()}</script>"""
CHROME = r"C:\Program Files\Google\Chrome\Application\chrome.exe"


def browser(part):
    """Runs one part with a test site, a server and a Chrome of its own, whose window stays behind the others."""
    said = []

    class Site(http.server.BaseHTTPRequestHandler):
        def do_GET(self):
            path = urllib.parse.unquote(self.path)
            said.extend([path[5:]] if path.startswith("/say?") else [])
            time.sleep(2.5 if path == "/two" else 0)  # slow on purpose
            self.send_response(200)
            self.send_header("Content-Type", "text/html; charset=utf-8")
            self.end_headers()
            pages = {"/": PAGE, "/data": '{"open": 3}'}
            self.wfile.write(pages.get(path, "<!doctype html><title>Page two</title><h1>Second page</h1>").encode())

        def log_message(self, *_):
            pass

    site = http.server.ThreadingHTTPServer(("127.0.0.1", 0), Site)
    site.handle_error = lambda *_: None  # the browser hangs up when it closes
    threading.Thread(target=site.serve_forever, daemon=True).start()
    port, profile = site.server_address[1], tempfile.mkdtemp(prefix="deskhand-chrome-")
    args = (f'--user-data-dir="{profile}" --no-first-run --no-default-browser-check --disable-sync --disable-extensions '
            f'--allow-browser-signin=false --ignore-certificate-errors --host-resolver-rules="MAP test.claude.ai 127.0.0.1:{port}"')
    first = subprocess.Popen(f'"{CHROME}" {args} --no-startup-window')
    desk = Server(os.path.join(HERE, "bin", "deskhand.exe"),
                  env={**os.environ, "DESKHAND_BROWSER_ARGS": args, "CLAUDE_PLUGIN_DATA": profile})
    app = "Google Chrome"

    def act(*steps, **options):
        for _ in range(600):  # the user comes first: over a full-screen app nothing opens and no page wakes up
            if not fullscreen():
                break
            time.sleep(0.1)
        said.clear()
        text, shot = desk.tool("act", app=app, steps=list(steps), **options)
        time.sleep(0.3)
        return text, shot, list(said)

    try:
        part(desk, app, act, port)
    except Exception as error:
        expect(f"{part.__name__} ran to the end", False, repr(error))
    finally:
        desk.process.stdin.close()
        desk.process.wait(10)
        first.kill()
        subprocess.run(["powershell", "-NoProfile", "-Command", "Get-CimInstance Win32_Process -Filter \"name='chrome.exe'\" | "
                        f"? {{ $_.CommandLine -like '*{os.path.basename(profile)}*' }} | % {{ Stop-Process -Id $_.ProcessId -Force "
                        "-ErrorAction SilentlyContinue }"])
        site.shutdown()
        time.sleep(1)
        shutil.rmtree(profile, ignore_errors=True)


def web(desk, app, act, port):
    """Web pages."""
    had = front()
    text, _ = desk.tool("act", app=app, steps=[{"open": f"http://127.0.0.1:{port}/"}])
    expect("web: refuses an unapproved browser", "not approved" in text, text)
    desk.tool("request_access", apps=["Clipboard", app], reason="test")
    start = time.monotonic()
    text, shot, _ = act({"open": f"http://127.0.0.1:{port}/"})
    expect("web: opens a page behind the others and lists it", all(n in text for n in ("Desk test", "3 open orders", "Send order"))
           and "hunter2" not in text and not shot, text)
    expect("web: leaves the browser's own buttons out", "Reload" not in text and "Address and search" not in text, text)
    print(f"      opened in {time.monotonic() - start:.1f} s, {len(text)} characters")
    text, shot, heard = act({"type": "Zoë 14:30", "in": "Name"}, {"click": "Express"}, {"click": "Send order"}, real=False)
    expect("web: fills in and sends a form in the background", heard == ["sent Zoë 14:30 Small true"] and "sent Zoë" in text, (heard, text))
    text, _, heard = act({"click": "Size"}, {"click": "Large"}, {"click": "Send order"}, real=HANDS or False)
    expect("web: chooses from a drop-down list", heard == ["sent Zoë 14:30 Large true"], (heard, text))
    text, _, heard = act({"type": "Small", "in": "Size"}, {"type": "Ann", "in": "Name", "replace": True}, {"key": "enter"}, real=False)
    expect("web: sets a list like a box, and sends with enter", heard == ["sent Ann Small true"], (heard, text))
    text, _, heard = act({"right_click": "Own menu"}, real=False)
    expect("web: right-clicks", heard == ["own menu"], (heard, text))
    text, _, _ = act({"right_click": "Orders"}, real=False)
    after, _, _ = act({"key": "esc"}, real=False)
    expect("web: opens the browser's menu and closes it again", "new menu" in text and "Ctrl+P" in text and "menu closed" in after, (text, after))
    text, _, _ = act({"right_click": "Orders"}, {"click": "Reload"}, real=False)
    after, _, heard = act({"click": "Send order"}, real=False)
    expect("web: chooses from the browser's menu, which then closes", heard == ["sent  Small false"], (heard, text, after))
    _, shot = desk.tool("look", app=app, picture=True)

    def corner(colour):
        """Top left corner of the first thing in this colour. Colours can be a little off in a picture."""
        near = lambda at: sum(abs(a - b) for a, b in zip(shot.getpixel(at), colour)) < 30
        return next((x, y) for y in range(shot.height) for x in range(shot.width) if near((x, y)))

    (left, top), link = corner(GREEN), corner((221, 0, 255))
    text, _, heard = act({"drag": [[left + 20, top + 20], [left + 150, top + 70], [left + 220, top + 30]]}, real=False)
    drawn = [int(n) for n in re.findall(r"\d+", heard[0])] if heard else [0, 0]
    expect("web: draws on a page", heard and heard[0].endswith("in steps") and 218 <= drawn[0] <= 226 and 28 <= drawn[1] <= 36, (heard, text))
    text, _, heard = act({"click": [left + 50, top + 50], "hold": "ctrl"}, real=False)
    expect("web: clicks a spot while a key is held", heard and heard[0].endswith("ctrl"), (heard, text))
    text, _, heard = act({"drag": [[link[0] + 30, link[1] + 8], [left + 50, top + 50]]}, real=False)
    expect("web: never drags a link without the user's mouse", "needs the real mouse" in text and not heard, (heard, text))
    text, _, heard = act({"type": "x", "in": "Password"}, real=False)
    expect("web: refuses to type a password", "password" in text and "Stopped" in text, text)
    text, _, heard = act({"click": "Very bottom"}, real=False)
    expect("web: scrolls to a button further down", heard == ["bottom"], (heard, text))
    text, _, _ = act({"click": "Go to page two"}, real=False)
    expect("web: follows a link and says where it went", "Second page" in text and "/two" in text and len(text) < 400, text)
    text, shot = desk.tool("look", app=app, picture=True)
    expect("web: draws the page although other windows cover it", shot and len(set(shot.crop((0, 90, 400, 260)).get_flattened_data())) > 5, text)
    text, _, _ = act({"open": "javascript:alert(1)"}, {"click": "x"})
    expect("web: opens only web addresses", "Page two" not in text and "Desk test" not in text, text)
    text, _, heard = act({"click": "Send order"}, {"open": f"http://127.0.0.1:{port}/"})
    expect("web: open has to come first", "first" in text and not heard, text)
    text, shot, _ = act({"click": "Chrome"}, {"click": "Settings"}, {"wait": 1}, real=False, picture=True)
    seen, view = desk.tool("look", app=app, picture=True)
    expect("web: keeps the browser's settings and passwords closed", "never available" in text and "never available" in seen
           and not shot and not view and "Autofill" not in text + seen, (text, seen))
    text, _, heard = act({"close": True})
    expect("web: closes its window", "closed" in text, text)
    text, _, heard = act({"open": f"http://test.claude.ai:{port}/"}, {"click": "Send order"})
    expect("web: never clicks on Claude's own pages", "view only" in text and not heard, (heard, text))
    expect("web: kept the focus where it was", front() == had, (title(front()), title(had)))


def scripts(desk, app, act, port):
    """Developer tools and scripts, on pages in Chrome."""
    had, page = front(), f"http://127.0.0.1:{port}/"

    def run(code, **options):
        return desk.tool("run", app=app, code=code, **options)[0]

    expect("run: refuses an unapproved app", "not approved" in run("click(1)"))
    desk.tool("request_access", apps=[app], reason="test")
    text, _, _ = act({"open": page})
    expect("devtools: only in the browser opened for it", "devtools" in act({"js": "1"})[0])
    act({"close": True})
    text, _, _ = act({"open": page, "devtools": True})
    expect("devtools: opens a page", "Desk test" in text and "3 open orders" in text, text)
    text, _, _ = act({"js": "document.title"}, {"js": "await fetch('/data').then(r => r.json())"})
    expect("devtools: runs JavaScript", "js: Desk test" in text and 'js: {"open":3}' in text, text)
    requests, _ = desk.tool("look", app=app, devtools="network")
    found = re.search(r"^(\d+) fetch GET \S+/data: 200", requests, re.M)
    expect("devtools: shows requests and what came back", found and '{"open": 3}' in desk.tool("look", app=app, devtools=int(found[1]))[0], requests)
    text, _, _ = act({"type": "Medium", "in": "Size"}, real=False)
    expect("devtools: reports a new error by itself", "missingThing is not defined" in text, text)
    expect("devtools: shows the console", "missingThing" in desk.tool("look", app=app, devtools="console")[0])
    with tempfile.TemporaryDirectory() as folder:
        path = os.path.join(folder, "orders.csv")
        with open(path, "w", encoding="utf-8") as file:
            file.write("name;size\nZoë;Large\n\"Ann; B\";Small\nمرحبا;Large\n")
        start = time.monotonic()
        text = run("""let sent = [];
            for r in rows(input.path) { fill("Name", r.name); fill("Size", r.size); click("Send order"); sent.push(find("sent ")); }
            print(sent.len()); value("Name")""", input={"path": path}, real=False)
        took = time.monotonic() - start
    expect("run: does the same for every row of a file", text == "3\nمرحبا\nDone, 9 actions.", text)
    print(f"      9 actions in {took:.1f} s")
    text = run('fill("Name", "a");\nclick("No such thing");\nfill("Name", "b")', real=False)
    expect("run: stops at the first error and says where", "in line 2 after 1 action" in text and "No such thing" in text
           and 'Name = "a"' in desk.tool("look", app=app, find="Name")[0], text)
    expect("run: reaches no other files and no other apps", all("Stopped" in run(code) for code in (
        'rows("C:/Windows/win.ini")', 'use_app("Notepad"); look()', 'import "x" as x;', 'eval("1")')))
    text, _, _ = act({"close": True})
    expect("run: kept the focus where it was", front() == had and "closed" in text, (title(front()), title(had), text))


def on_own_station(jobs):
    """Runs programs one after the other on a new window station, which shares nothing with the user's desktop and has a
    clipboard of its own. A job is (command, input) and gives its output. Stops when a job returns False."""
    class Startup(ctypes.Structure):
        _fields_ = [("cb", ctypes.c_ulong), ("a", ctypes.c_wchar_p), ("desktop", ctypes.c_wchar_p), ("title", ctypes.c_wchar_p),
                    ("n", ctypes.c_ulong * 8), ("b", ctypes.c_ushort * 2), ("c", ctypes.c_void_p), ("std", ctypes.c_void_p * 3)]
    user32, kernel32, name = ctypes.windll.user32, ctypes.windll.kernel32, ctypes.create_unicode_buffer(100)
    for made in (user32.CreateWindowStationW, user32.CreateDesktopW, user32.GetProcessWindowStation):
        made.restype = ctypes.c_void_p
    mine, station = user32.GetProcessWindowStation(), user32.CreateWindowStationW(None, 0, 0x37F, None)
    user32.GetUserObjectInformationW(ctypes.c_void_p(station), 2, name, 200, None)
    user32.SetProcessWindowStation(ctypes.c_void_p(station))
    desktop = user32.CreateDesktopW("check", None, None, 0, 0x1FF, None)
    user32.SetProcessWindowStation(ctypes.c_void_p(mine))
    assert station and desktop and name.value.lower() != "winsta0", "no window station of its own"
    for command, given, judge in jobs:
        with tempfile.TemporaryFile() as out, tempfile.TemporaryFile() as into:
            into.write(given.encode())
            into.seek(0)
            pipes = [msvcrt.get_osfhandle(file.fileno()) for file in (into, out, out)]
            for pipe in pipes:
                os.set_handle_inheritable(pipe, True)
            start, made = Startup(desktop=name.value + "\\check"), (ctypes.c_void_p * 4)()
            start.cb, start.n[7], start.std[:] = ctypes.sizeof(start), 0x100, pipes
            assert kernel32.CreateProcessW(None, ctypes.create_unicode_buffer(subprocess.list2cmdline(command)), None, None, True,
                                           0x08000000, None, None, ctypes.byref(start), made), "could not start " + command[0]
            kernel32.WaitForSingleObject(ctypes.c_void_p(made[0]), 20000)
            out.seek(0)
            if judge(out.read().decode("utf-8", "replace")) is False:
                break
    user32.CloseDesktop(ctypes.c_void_p(desktop))
    user32.CloseWindowStation(ctypes.c_void_p(station))


def copy_as(what):
    """Puts something other than plain text on the clipboard of this window station."""
    user32, kernel32 = ctypes.windll.user32, ctypes.windll.kernel32
    kernel32.GlobalAlloc.restype = kernel32.GlobalLock.restype = user32.CreateWindowExW.restype = ctypes.c_void_p
    user32.GetProcessWindowStation.restype, name = ctypes.c_void_p, ctypes.create_unicode_buffer(100)
    user32.GetUserObjectInformationW(ctypes.c_void_p(user32.GetProcessWindowStation()), 2, name, 200, None)
    if name.value.lower() == "winsta0":
        return "this is the user's clipboard"
    window = user32.CreateWindowExW(0, "STATIC", None, 0, 0, 0, 0, 0, None, None, None, None)
    picture = io.BytesIO()
    Image.new("RGB", (40, 30), GREEN).save(picture, "BMP")
    text = "hunter2\0".encode("utf-16-le")
    things = {"secret": [(13, text), (user32.RegisterClipboardFormatW("ExcludeClipboardContentFromMonitorProcessing"), b"\1")],
              "history": [(13, text), (user32.RegisterClipboardFormatW("CanIncludeInClipboardHistory"), bytes(4))],
              "files": [(15, struct.pack("<IiiII", 20, 0, 0, 0, 1) + "C:\\a b.txt\0D:\\مرحبا.png\0\0".encode("utf-16-le"))],
              "nothing": [], "picture": [(8, picture.getvalue()[14:])]}
    user32.OpenClipboard(ctypes.c_void_p(window))
    user32.EmptyClipboard()
    for kind, data in things[what]:
        memory = kernel32.GlobalAlloc(2, len(data))
        ctypes.memmove(ctypes.c_void_p(kernel32.GlobalLock(ctypes.c_void_p(memory))), data, len(data))
        kernel32.GlobalUnlock(ctypes.c_void_p(memory))
        user32.SetClipboardData(kind, ctypes.c_void_p(memory))
    user32.CloseClipboard()


def clipboard():
    """Never on the user's own clipboard."""
    def server(*calls, judge):
        calls = [("request_access", {"apps": ["Clipboard"], "reason": "test"}), *calls]
        given = [{"jsonrpc": "2.0", "id": n, "method": "tools/call", "params": {"name": name, "arguments": arguments}}
                 for n, (name, arguments) in enumerate(calls)]
        read = lambda out: judge(*[json.loads(line)["result"]["content"] for line in out.splitlines()])
        return [os.path.join(HERE, "bin", "deskhand.exe")], "".join(json.dumps(line) + "\n" for line in given), read

    def empty(access, look):
        expect("clipboard: is approved without being read", access[0]["text"] == "Clipboard: approved, full control", access)
        good = "Nothing is copied" in look[0]["text"]
        expect("clipboard: the test has one of its own", good, "it was not empty, so nothing was written")
        return good

    def copied(what, good):
        return [([sys.executable, os.path.abspath(__file__), "copy", what], "", lambda _: True),
                server(look, judge=lambda _, got: expect(f"clipboard: {what}", good(got) and "hunter2" not in str(got), got))]

    look, words = ("look", {"app": "Clipboard"}), "مرحبا 🙂\nline two"
    on_own_station([
        ([sys.executable, os.path.abspath(__file__), "copy", "nothing"], "", lambda _: True),
        server(look, judge=empty),
        server(("act", {"app": "Clipboard", "steps": [{"type": words}]}), look, judge=lambda _, done, got: expect(
            "clipboard: writes and reads text", got[0]["text"].replace("\r", "") == words, (done, got))),
        *copied("secret", lambda got: "marked as secret" in got[0]["text"]),
        *copied("history", lambda got: "marked as secret" in got[0]["text"]),
        *copied("files", lambda got: got[0]["text"] == "Copied files:\nC:\\a b.txt\nD:\\مرحبا.png"),
        *copied("picture", lambda got: Image.open(io.BytesIO(base64.b64decode(got[1]["data"]))).convert("RGB").getcolors() == [(1200, GREEN)])])


def run(part, exe):
    """One part with a window and a server of its own, so parts can run side by side."""
    app = f"deskhand-check-{part.__name__}"
    own = os.path.join(os.path.dirname(exe), app + ".exe")
    shutil.copyfile(exe, own)
    window = Pipe(own, *(["hands"] if HANDS else []))
    desk = Server(os.path.join(HERE, "bin", "deskhand.exe"))
    try:
        time.sleep(0.8)
        expect(f"{part.__name__}: refuses an unapproved app", "not approved" in desk.tool("look", app=app)[0])
        text, _ = desk.tool("request_access", apps=[app], reason="test")
        expect(f"{part.__name__}: takes the approval and lists the window", "full control" in text and "Press me" in text, text)
        part(desk, window, app)
    except Exception as error:
        expect(f"{part.__name__} ran to the end", False, repr(error))
    finally:
        window.process.kill()
        desk.process.stdin.close()
        desk.process.wait(10)


def main():
    only = [name for name in sys.argv[1:] if name != "hands"]
    folder = os.path.join(tempfile.gettempdir(), "deskhand-check")
    os.makedirs(folder, exist_ok=True)
    source, exe = os.path.join(folder, "check.cs"), os.path.join(folder, "deskhand-check.exe")
    with open(source, "w", encoding="utf-8") as file:
        file.write(SOURCE)
    subprocess.run([r"C:\Windows\Microsoft.NET\Framework64\v4.0.30319\csc.exe", "/nologo", "/target:winexe",
                    f"/out:{exe}", source], check=True)
    parts = [threading.Thread(target=run, args=(part, exe)) for part in ([hands] if HANDS else [protocol, looking, acting, typing])]
    if only:
        parts = [threading.Thread(target=run, args=(part, exe)) for part in (protocol, looking, acting, typing) if part.__name__ in only]
    if locked():
        print("The PC is locked, so the clipboard and web pages are left out.")
    elif os.path.exists(CHROME) and not HANDS:
        # one after the other, because each could take a new window of the other for its own
        parts.append(threading.Thread(target=lambda: [browser(part) for part in (web, scripts) if not only or part.__name__ in only]))
    if not HANDS and not only and not locked():
        clipboard()
    for part in parts:
        part.start()
    for part in parts:
        part.join()
    if os.path.exists(CHROME) and HANDS:
        browser(web)  # one after the other, because there is only one mouse
    expect("left the focus alone", not title(front()).startswith("deskhand"))
    print("all good" if not failures else f"{failures} failed")
    return failures


if __name__ == "__main__":
    if sys.argv[1:2] == ["copy"]:
        sys.exit(copy_as(sys.argv[2]))
    sys.exit(main())
