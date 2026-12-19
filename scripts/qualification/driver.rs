// Only linked into the disposable interaction binary, never the measured desktop.
use super::*;
use std::fs;

#[cfg(unix)]
const LINE: &str = "echo $$ > pid; read -r x; echo received:$x";
#[cfg(windows)]
const LINE: &str = "Set-Content pid $PID; $x=Read-Host; Write-Output received:$x";
#[cfg(unix)]
const WAIT: &str = "trap 'exit 42' INT; echo $$ > pid; read -r x";
#[cfg(windows)]
const WAIT: &str = "[Console]::TreatControlCAsInput=$true; Set-Content pid $PID; $k=[Console]::ReadKey($true); if ([int]$k.KeyChar -eq 3) { exit 42 }; exit 43";

pub struct Driver {
    app: Molt,
    commands: std::collections::VecDeque<&'static str>,
    frame: Vec<Event>,
    since: Instant,
    due: Instant,
    script: &'static str,
    url: bool,
}
impl Driver {
    pub fn new(app: Molt) -> Self {
        Self {
            app,
            commands: [
                "shortcut",
                "Enter a local command",
                "line",
                "Review command…",
                "Cancel",
                "Review command…",
                "Run once",
                "started",
                "resize",
                "Input for running process",
                "answer",
                "Send line",
                "result",
                "Review command…",
                "Cancel",
                "Clear",
                "Enter a local command",
                "wait",
                "Review command…",
                "Run once",
                "started",
                "Interrupt",
                "interrupted",
                "Review command…",
                "Run once",
                "started",
                "Stop",
                "stopped",
                "Preview",
                "3000",
                "port",
                "Open in browser",
                "handoff",
                "Open terminal",
                "Review command…",
                "Run once",
                "started",
                "close",
            ]
            .into(),
            frame: vec![],
            since: Instant::now(),
            due: Instant::now() + Duration::from_secs(1),
            script: LINE,
            url: false,
        }
    }
}
fn labels(ctx: &Context) -> BTreeMap<String, Pos2> {
    let mut layers = ctx.memory(|m| m.layer_ids().collect::<Vec<_>>());
    layers.push(LayerId::background());
    ctx.graphics(|graphics| {
        let mut labels = BTreeMap::new();
        for layer in layers {
            if let Some(list) = graphics.get(layer) {
                for item in list.all_entries() {
                    if let Shape::Text(t) = &item.shape {
                        let pos = t.pos + t.galley.size() * 0.5;
                        if item.clip_rect.contains(pos) {
                            labels.insert(t.galley.text().to_owned(), pos);
                        }
                    }
                }
            }
        }
        labels
    })
}
impl eframe::App for Driver {
    fn raw_input_hook(&mut self, _: &Context, input: &mut RawInput) {
        input.events.append(&mut self.frame);
    }
    fn update(&mut self, ctx: &Context, frame: &mut eframe::Frame) {
        self.app.update(ctx, frame);
        let port = std::env::var("QA_PORT").unwrap();
        ctx.output_mut(|o| {
            o.commands.retain(|cmd| {
                if let OutputCommand::OpenUrl(url) = cmd {
                    assert_eq!(url.url, format!("http://127.0.0.1:{port}/"));
                    assert!(!self.url);
                    self.url = true;
                    return std::env::var("GITHUB_ACTIONS").as_deref() == Ok("true");
                }
                true
            })
        });
        ctx.request_repaint_after(Duration::from_millis(32));
        if Instant::now() < self.due || ctx.will_discard() {
            return;
        }
        let Some(&cmd) = self.commands.front() else {
            return;
        };
        let root = self.app.session().cwd();
        let pid = root.join("pid");
        let live = self.app.bench.terminals.active(root);
        let labels = labels(ctx);
        let has = |s: &str| labels.contains_key(s);
        assert!(
            self.since.elapsed() < Duration::from_secs(18),
            "waiting for {cmd:?}, visible: {:?}",
            labels.keys()
        );
        assert!(self.app.workers.is_empty() && self.app.chats[self.app.active].draft.is_empty());
        let mut delay = 150;
        match cmd {
            "shortcut" => {
                for pressed in [true, false] {
                    self.frame.push(Event::Key {
                        key: Key::Num3,
                        physical_key: None,
                        pressed,
                        repeat: false,
                        modifiers: Modifiers::COMMAND,
                    });
                }
            }
            "line" | "wait" => {
                self.script = if cmd == "line" { LINE } else { WAIT };
                self.frame.push(Event::Text(self.script.into()));
            }
            "answer" => self.frame.push(Event::Text("probe07".into())),
            "port" => self.frame.push(Event::Text(port)),
            "started" => {
                if !live || !fs::read_to_string(&pid).is_ok_and(|s| s.trim().parse::<u32>().is_ok())
                {
                    return;
                }
                delay = 450;
            }
            "resize" => {
                ctx.send_viewport_cmd(ViewportCommand::InnerSize(vec2(900., 640.)));
                delay = 500;
            }
            "result" => {
                if live || !has("Exit 0") || !has("received:probe07") {
                    return;
                }
                assert!((ctx.content_rect().width() - 900.).abs() < 2.);
                fs::remove_file(pid).unwrap();
            }
            "interrupted" => {
                if live {
                    return;
                }
                let exit = labels.keys().find(|s| s.starts_with("Exit ")).unwrap();
                eprintln!("Interrupt: {exit}");
                assert_eq!(exit, "Exit 42");
                fs::remove_file(pid).unwrap();
            }
            "stopped" => {
                if live || !has("Stopped") {
                    return;
                }
                fs::remove_file(pid).unwrap();
            }
            "handoff" => {
                if !self.url {
                    return;
                }
                delay = 700;
            }
            "close" => {
                assert!(live);
                fs::write(root.join("passed"), "quit with live job").unwrap();
                ctx.send_viewport_cmd(ViewportCommand::Close);
            }
            label => {
                let Some(&pos) = labels.get(label) else {
                    return;
                };
                if matches!(label, "Run once" | "Cancel") {
                    assert!(!live && !pid.exists());
                    assert!(
                        labels
                            .keys()
                            .any(|s| s.starts_with(&root.display().to_string())
                                && s.ends_with(self.script)),
                        "Wrong review: {:?}",
                        labels.keys()
                    );
                }
                if label == "Review command…" {
                    assert!(!live && !pid.exists());
                }
                if label == "Open in browser" {
                    assert!(!self.url);
                }
                self.frame.push(Event::PointerMoved(pos));
                for pressed in [true, false] {
                    self.frame.push(Event::PointerButton {
                        pos,
                        button: PointerButton::Primary,
                        pressed,
                        modifiers: Modifiers::NONE,
                    });
                }
            }
        }
        eprintln!("UI step: {cmd}");
        self.commands.pop_front();
        self.since = Instant::now();
        self.due = self.since + Duration::from_millis(delay);
    }
}
