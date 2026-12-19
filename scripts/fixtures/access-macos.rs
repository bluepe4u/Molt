// Included by access-macos.py in a disposable macOS desktop only.
unsafe extern "C" {
    fn check_review(path: *const std::ffi::c_char) -> u32;
}

pub struct Probe {
    app: Molt,
    pressed: bool,
    last: u32,
}

impl Probe {
    pub fn new(ctx: &Context, cwd: PathBuf, explicit: bool) -> Self {
        let mut app = Molt::new(ctx, cwd, explicit);
        assert!(app.store.is_some() && app.chats.len() == 1);
        let session = &mut app.chats[0].session;
        let _ = session.submit("Offline accessibility check".into(), None);
        let proposal =
            serde_json::json!({"molt":"shell","command":"echo '**literal**'","timeout_s":17});
        let reply = serde_json::json!({"type":"result","subtype":"success","is_error":false,
            "stop_reason":"end_turn","result":proposal.to_string()});
        session.receive(agent::Completion::parse(&reply.to_string()).map(Reply::Model));
        assert!(session.review().is_some());
        Self {
            app,
            pressed: false,
            last: 0,
        }
    }
}

impl eframe::App for Probe {
    fn update(&mut self, ctx: &Context, frame: &mut eframe::Frame) {
        self.app.update(ctx, frame);
        assert!(self.app.workers.is_empty());
        if self.pressed && self.app.session().review().is_none() {
            assert_eq!(
                self.app.session().history.last().unwrap().text,
                "Command denied."
            );
            println!("PASS AppKit literal review and native Deny action");
            ctx.send_viewport_cmd(ViewportCommand::Close);
            return;
        }
        if !self.pressed {
            let path = std::ffi::CString::new(self.app.session().cwd().to_str().unwrap()).unwrap();
            // Main thread, valid NUL-terminated path for the duration of the call.
            let flags = unsafe { check_review(path.as_ptr()) };
            if flags != self.last {
                eprintln!("AppKit checks: {flags:07b}");
                self.last = flags;
            }
            self.pressed = flags == 127;
        }
        ctx.request_repaint_after(Duration::from_millis(100));
    }
}
