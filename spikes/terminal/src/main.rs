//! Runs real shells in a pseudo terminal and checks what two terminal emulators make of their
//! output: `alacritty_terminal` and `vt100`. Usage: terminal-spike [WSL distribution]

use std::error::Error;
use std::io::{Read, Write};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};

use alacritty_terminal::event::{Event, EventListener};
use alacritty_terminal::grid::Dimensions;
use alacritty_terminal::index::{Column, Line};
use alacritty_terminal::term::cell::Flags;
use alacritty_terminal::term::{Config, Term, TermMode};
use alacritty_terminal::vte::ansi::Processor;
use portable_pty::{Child, CommandBuilder, MasterPty, PtySize, native_pty_system};

fn nz(value: usize) -> std::num::NonZeroU16 {
    std::num::NonZeroU16::new(value as u16).unwrap_or(std::num::NonZeroU16::MIN)
}

type Result<T> = std::result::Result<T, Box<dyn Error>>;

const COLUMNS: usize = 80;
const LINES: usize = 24;

#[derive(Clone, Copy)]
struct Size(usize, usize);

impl Dimensions for Size {
    fn total_lines(&self) -> usize {
        self.1
    }
    fn screen_lines(&self) -> usize {
        self.1
    }
    fn columns(&self) -> usize {
        self.0
    }
}

/// Collects what the emulator wants written back (answers to queries of the program).
#[derive(Clone)]
struct Replies(Sender<String>);

impl EventListener for Replies {
    fn send_event(&self, event: Event) {
        if let Event::PtyWrite(text) = event {
            let _ = self.0.send(text);
        }
    }
}

struct Session {
    master: Box<dyn MasterPty + Send>,
    child: Box<dyn Child + Send + Sync>,
    writer: Box<dyn Write + Send>,
    output: Receiver<Vec<u8>>,
    term: Term<Replies>,
    processor: Processor,
    replies: Receiver<String>,
    vt: vt100::Parser,
    /// Everything received, to replay it for the throughput measurement.
    raw: Vec<u8>,
}

fn pty_size(columns: usize, lines: usize) -> PtySize {
    PtySize {
        rows: lines as u16,
        cols: columns as u16,
        pixel_width: 0,
        pixel_height: 0,
    }
}

impl Session {
    fn start(program: &[&str], cwd: Option<&str>) -> Result<Session> {
        let pair = native_pty_system().openpty(pty_size(COLUMNS, LINES))?;
        let mut command = CommandBuilder::new(program[0]);
        command.args(&program[1..]);
        if let Some(cwd) = cwd {
            command.cwd(cwd);
        }
        command.env("TERM", "xterm-256color");
        let child = pair.slave.spawn_command(command)?;
        drop(pair.slave);
        let mut reader = pair.master.try_clone_reader()?;
        let writer = pair.master.take_writer()?;
        let (sender, output) = channel();
        std::thread::spawn(move || {
            let mut buffer = [0; 65536];
            while let Ok(length) = reader.read(&mut buffer) {
                if length == 0 || sender.send(buffer[..length].to_vec()).is_err() {
                    break;
                }
            }
        });
        let (reply, replies) = channel();
        Ok(Session {
            master: pair.master,
            child,
            writer,
            output,
            term: Term::new(Config::default(), &Size(COLUMNS, LINES), Replies(reply)),
            processor: Processor::new(),
            replies,
            vt: vt100::Parser::new(nz(LINES), nz(COLUMNS), 1000),
            raw: Vec::new(),
        })
    }

    fn send(&mut self, text: &str) -> Result<()> {
        self.writer.write_all(text.as_bytes())?;
        self.writer.flush()?;
        Ok(())
    }

    /// Feeds output into both emulators until `done` or the time is up.
    fn pump(&mut self, limit: Duration, done: impl Fn(&Session) -> bool) -> Result<bool> {
        let end = Instant::now() + limit;
        loop {
            if done(self) {
                return Ok(true);
            }
            let left = end.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Ok(false);
            }
            if let Ok(bytes) = self
                .output
                .recv_timeout(left.min(Duration::from_millis(100)))
            {
                self.processor.advance(&mut self.term, &bytes);
                self.vt.process(&bytes);
                self.raw.extend_from_slice(&bytes);
                // Programs (and ConPTY) ask for the cursor position and wait for the answer.
                while let Ok(reply) = self.replies.try_recv() {
                    self.send(&reply)?;
                }
            }
        }
    }

    fn alacritty_text(&self) -> String {
        let grid = self.term.grid();
        (0..grid.screen_lines())
            .map(|line| {
                let row = &grid[Line(line as i32)];
                // A wide character is followed by a placeholder cell.
                let text: String = (0..grid.columns())
                    .map(|column| &row[Column(column)])
                    .filter(|cell| !cell.flags.contains(Flags::WIDE_CHAR_SPACER))
                    .map(|cell| cell.c)
                    .filter(|&c| c != '\0')
                    .collect();
                text.trim_end().to_owned()
            })
            .collect::<Vec<_>>()
            .join("\n")
    }

    /// Whether both screens show `text`; line wraps are ignored.
    fn shows(&self, text: &str) -> (bool, bool) {
        let flat = |screen: String| screen.replace('\n', "");
        (
            flat(self.alacritty_text()).contains(text),
            flat(self.vt.screen().contents()).contains(text),
        )
    }

    fn wait_for(&mut self, text: &str, limit: Duration) -> Result<bool> {
        self.pump(limit, |s| s.shows(text).0 || s.shows(text).1)
    }

    fn resize(&mut self, columns: usize, lines: usize) -> Result<()> {
        self.master.resize(pty_size(columns, lines))?;
        self.term.resize(Size(columns, lines));
        self.vt.screen_mut().set_size(nz(lines), nz(columns));
        Ok(())
    }

    /// The color of the first cell of `word` in both emulators.
    fn colors_of(&self, word: &str) -> (String, String) {
        // The last place: the output, not the typed command.
        let find = |screen: &str| {
            screen
                .lines()
                .enumerate()
                .filter_map(|(line, text)| {
                    let at = text.find(word)?;
                    Some((line, text[..at].chars().count()))
                })
                .last()
        };
        let alacritty = find(&self.alacritty_text()).map_or("not found".to_owned(), |(l, c)| {
            format!("{:?}", self.term.grid()[Line(l as i32)][Column(c)].fg)
        });
        // Row by row: `contents` joins wrapped lines.
        let width = self.vt.screen().size().1;
        let rows: Vec<String> = self.vt.screen().rows(0, width.get()).collect();
        let vt = find(&rows.join("\n")).map_or("not found".to_owned(), |(l, c)| {
            self.vt
                .screen()
                .cell(l as u16, c as u16)
                .map_or("no cell".to_owned(), |cell| format!("{:?}", cell.fgcolor()))
        });
        (alacritty, vt)
    }

    fn alt_screen(&self) -> (bool, bool) {
        (
            self.term.mode().contains(TermMode::ALT_SCREEN),
            self.vt.screen().alternate_screen(),
        )
    }

    fn end(mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn report(what: &str, found: (bool, bool)) {
    println!("  {what:<44} alacritty: {:<5}  vt100: {}", found.0, found.1);
}

const LONG: Duration = Duration::from_secs(20);

/// The checks that work the same way in every shell. `echo` makes a command that prints its
/// argument; `marker` one that prints `DONE-2`.
fn common(session: &mut Session, color: &str, unicode: &str) -> Result<()> {
    session.send(color)?;
    session.wait_for("GREENWORD", LONG)?;
    session.pump(Duration::from_millis(700), |_| false)?;
    let (a, v) = session.colors_of("REDWORD");
    println!("  color of a red word                          alacritty: {a}  vt100: {v}");
    session.send(unicode)?;
    session.wait_for("漢字", LONG)?;
    session.pump(Duration::from_millis(700), |_| false)?;
    report("umlauts and euro sign", session.shows("äöü€"));
    report("wide characters", session.shows("漢字"));
    Ok(())
}

fn powershell(program: &str, cwd: &str) -> Result<()> {
    println!("== {program}, started in {cwd}");
    let mut session = Session::start(&[program, "-NoLogo", "-NoProfile"], Some(cwd))?;
    let started = Instant::now();
    session.wait_for("PS ", LONG)?;
    println!(
        "  first prompt after {:.1} s",
        started.elapsed().as_secs_f64()
    );
    session
        .send("[Console]::OutputEncoding=[Text.Encoding]::UTF8; (Get-Location).ProviderPath\r")?;
    session.pump(Duration::from_secs(3), |_| false)?;
    let leaf = cwd.rsplit('\\').next().unwrap_or(cwd);
    let screen = session.alacritty_text().replace('\n', "");
    println!(
        "  starts in the directory: {}",
        screen.matches(leaf).count() >= 2
    );
    session.send("cls\r")?;
    session.pump(Duration::from_secs(1), |_| false)?;
    common(
        &mut session,
        "$e=[char]27; Write-Host \"$e[31mREDWORD$e[0m GREEN$('WORD')\"\r",
        "Write-Host 'äöü€ 漢字'\r",
    )?;
    session.resize(100, 30)?;
    session.send("cls; 'W=' + $Host.UI.RawUI.WindowSize.Width\r")?;
    session.pump(Duration::from_secs(3), |_| false)?;
    report("resize reaches the program (W=100)", session.shows("W=100"));
    session.end();
    Ok(())
}

fn cmd(cwd: &str) -> Result<()> {
    println!("== cmd.exe, started in {cwd}");
    let mut session = Session::start(&["cmd.exe"], Some(cwd))?;
    session.pump(Duration::from_secs(3), |_| false)?;
    session.send("cd\r")?;
    session.pump(Duration::from_secs(2), |_| false)?;
    println!("  screen:\n{}", session.alacritty_text().trim_end());
    session.end();
    Ok(())
}

fn wsl_shell(distro: &str) -> Result<()> {
    let folder = "/tmp/phpr term spike";
    let status = std::process::Command::new("wsl.exe")
        .args(["-d", distro, "--exec", "mkdir", "-p", folder])
        .status()?;
    println!("== bash in {distro}, started in {folder} ({status})");
    let mut session = Session::start(
        &[
            "wsl.exe",
            "-d",
            distro,
            "--cd",
            folder,
            "--exec",
            "bash",
            "--noprofile",
            "--norc",
        ],
        None,
    )?;
    let started = Instant::now();
    session.wait_for("$ ", LONG)?;
    println!(
        "  first prompt after {:.1} s",
        started.elapsed().as_secs_f64()
    );
    session.send("clear; pwd\r")?;
    session.pump(Duration::from_secs(2), |_| false)?;
    report("starts in the directory", session.shows(folder));
    session.send("export LANG=C.UTF-8; clear\r")?;
    common(
        &mut session,
        "printf '\\033[31mREDWORD\\033[0m GREEN%s\\n' WORD\r",
        "echo 'äöü€ 漢字'\r",
    )?;
    session.resize(100, 30)?;
    session.send("clear; stty size\r")?;
    session.pump(Duration::from_secs(2), |_| false)?;
    report(
        "resize reaches the program (30 100)",
        session.shows("30 100"),
    );

    for (program, quit) in [("vim -u NONE", ":q!\r"), ("htop", "q")] {
        session.send(&format!("clear; {program}\r"))?;
        let opened = session.pump(Duration::from_secs(6), |s| s.alt_screen().0)?;
        session.pump(Duration::from_millis(1500), |_| false)?;
        report(&format!("{program}: full screen on"), session.alt_screen());
        let marker = if program == "htop" {
            "Load average"
        } else {
            "VIM"
        };
        report(&format!("{program}: shows {marker}"), session.shows(marker));
        // The two screens agree character by character?
        let width = session.vt.screen().size().1.get();
        let rows: Vec<String> = session.vt.screen().rows(0, width).collect();
        let (a, v) = (
            session.alacritty_text(),
            rows.join(
                "
",
            ),
        );
        let differing = a
            .lines()
            .zip(v.lines())
            .filter(|(a, v)| a.trim_end() != v.trim_end())
            .inspect(|(a, v)| {
                println!(
                    "    alacritty |{a}|
    vt100     |{}|",
                    v.trim_end()
                )
            })
            .count();
        println!("  {program}: lines where the emulators differ: {differing}");
        session.send(quit)?;
        session.pump(Duration::from_secs(3), |s| opened && !s.alt_screen().0)?;
        session.send("\r")?;
        session.pump(Duration::from_millis(700), |_| false)?;
        report(&format!("{program}: full screen off after quit"), {
            let on = session.alt_screen();
            (!on.0, !on.1)
        });
    }

    session.raw.clear();
    session.send("clear; seq 1 300000; echo DONE-$((1+1))\r")?;
    let started = Instant::now();
    session.pump(Duration::from_secs(60), |s| s.shows("DONE-2").0)?;
    let live = started.elapsed().as_secs_f64();
    let bytes = std::mem::take(&mut session.raw);
    println!(
        "  300,000 lines: {live:.2} s through the pseudo terminal, {:.1} MB",
        bytes.len() as f64 / 1e6
    );
    replay("plain lines", &bytes);
    session.send("clear; for i in $(seq 1 20000); do printf '\\033[3%dmline %d äöü\\033[0m\\n' $((i%8)) $i; done; echo DONE-$((2+2))\r")?;
    session.pump(Duration::from_secs(60), |s| s.shows("DONE-4").0)?;
    replay("colored lines", &std::mem::take(&mut session.raw));

    session.send("sleep 300\r")?;
    session.pump(Duration::from_secs(1), |_| false)?;
    session.end();
    std::thread::sleep(Duration::from_secs(2));
    let left = std::process::Command::new("wsl.exe")
        .args(["-d", distro, "--exec", "pgrep", "-cf", "^sleep 300$"])
        .output()?;
    println!(
        "  processes left after killing the shell: {}",
        String::from_utf8_lossy(&left.stdout).trim()
    );
    Ok(())
}

/// Parsing alone, without the pseudo terminal.
fn replay(what: &str, bytes: &[u8]) {
    let mut data = Vec::new();
    while data.len() < 50_000_000 && !bytes.is_empty() {
        data.extend_from_slice(bytes);
    }
    let speed = |seconds: f64| data.len() as f64 / 1e6 / seconds;
    let (reply, _replies) = channel();
    let mut term = Term::new(Config::default(), &Size(100, 30), Replies(reply));
    let mut processor: Processor = Processor::new();
    let started = Instant::now();
    for chunk in data.chunks(65536) {
        processor.advance(&mut term, chunk);
    }
    let alacritty = speed(started.elapsed().as_secs_f64());
    let mut vt = vt100::Parser::new(nz(30), nz(100), 10_000);
    let started = Instant::now();
    for chunk in data.chunks(65536) {
        vt.process(chunk);
    }
    let vt = speed(started.elapsed().as_secs_f64());
    println!("  parsing {what}: alacritty {alacritty:.0} MB/s, vt100 {vt:.0} MB/s");
}

fn main() -> Result<()> {
    let distro = std::env::args().nth(1);
    let local = std::env::temp_dir().join("phpr term spike");
    std::fs::create_dir_all(&local)?;
    let local = local.to_string_lossy().into_owned();
    powershell("powershell.exe", &local)?;
    powershell("pwsh.exe", &local).unwrap_or_else(|err| println!("  pwsh: {err}"));
    if let Some(distro) = &distro {
        wsl_shell(distro)?;
        // A Windows shell for a project inside the distribution starts in its share.
        let share = format!(r"\\wsl.localhost\{distro}\tmp\phpr term spike");
        powershell("powershell.exe", &share)?;
        cmd(&share)?;
        std::process::Command::new("wsl.exe")
            .args(["-d", distro, "--exec", "rmdir", "/tmp/phpr term spike"])
            .status()?;
    }
    std::fs::remove_dir_all(local)?;
    Ok(())
}
