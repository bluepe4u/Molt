// Included only in a temporary copy of the desktop by active-macos.py.
use super::*;
use std::io::Read;

pub struct Driver {
    app: Molt,
    signals: mpsc::Receiver<u8>,
    started: Option<Instant>,
    preview: Option<Duration>,
}

impl Driver {
    pub fn new(ctx: &Context, root: PathBuf, explicit_project: bool) -> Self {
        let app = Molt::new(ctx, root, explicit_project);
        assert!(app.store.is_some() && app.chats.len() == 1);
        let (tx, signals) = mpsc::channel();
        let wake = ctx.clone();
        thread::spawn(move || {
            let mut input = std::io::stdin().lock();
            let mut byte = [0];
            while input.read_exact(&mut byte).is_ok() && tx.send(byte[0]).is_ok() {
                wake.request_repaint();
            }
        });
        Self {
            app,
            signals,
            started: None,
            preview: None,
        }
    }
}

impl eframe::App for Driver {
    fn update(&mut self, ctx: &Context, frame: &mut eframe::Frame) {
        if let Ok(signal) = self.signals.try_recv() {
            assert!(self.started.is_none() && self.app.workers.is_empty());
            if signal == b'q' {
                ctx.send_viewport_cmd(ViewportCommand::Close);
                return;
            }
            assert_eq!(signal, b'g');
            let mut chat = Chat::new(self.app.session().cwd().to_owned());
            chat.session.policy = Policy::ChatOnly;
            chat.session.model = Model::new(provider::Provider::Ollama).with_id("molt-fixture");
            self.started = Some(Instant::now());
            let job = chat.session.submit(
                "Return the offline calibration sequence. No tools.".into(),
                None,
            );
            self.app.chats.clear();
            self.app.active = self.app.insert_chat(chat);
            self.app.launch(ctx, self.app.active, job);
        }
        self.app.update(ctx, frame);
        let Some(start) = self.started else {
            return;
        };
        if let Some(worker) = self.app.workers.get(&self.app.active) {
            if !worker.preview.text.is_empty() && self.preview.is_none() {
                self.preview = Some(start.elapsed());
            }
            return;
        }
        let session = self.app.session();
        assert!(session.review().is_none() && session.history.len() == 2);
        assert!(
            session.history[1].role == agent::Role::Assistant,
            "fixture failed: {}",
            session.history[1].text
        );
        assert_eq!(session.meter.calls, 1);
        println!(
            "{}",
            serde_json::json!({
                "wall_us":start.elapsed().as_micros(),
                "preview_us":self.preview.take().map(|d| d.as_micros()),
                "answer":session.history[1].text,
                "input":session.meter.details.input,
                "output":session.meter.details.output,
            })
        );
        self.started = None;
    }
}
