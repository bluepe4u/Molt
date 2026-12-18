//! One coalescing mailbox per job. There is no event queue to fill while the UI
//! is asleep. A new job never sees an old producer, even in the same chat.
use crate::agent::Delta;
use eframe::egui::Context;
use std::{
    sync::{Arc, Mutex},
    time::Duration,
};

const MAX_PREVIEW: usize = 64 * 1024;

#[derive(Default, Clone)]
pub(crate) struct Preview {
    pub text: String,
    pub summary: String,
    pub stdout: String,
    pub stderr: String,
    pub clipped: bool,
}
impl Preview {
    pub fn empty(&self) -> bool {
        self.text.is_empty()
            && self.summary.is_empty()
            && self.stdout.is_empty()
            && self.stderr.is_empty()
    }
    fn append(&mut self, delta: Delta<'_>) {
        let (target, part) = match delta {
            Delta::Text(s) => (&mut self.text, s),
            Delta::Summary(s) => (&mut self.summary, s),
            Delta::Stdout(s) => (&mut self.stdout, s),
            Delta::Stderr(s) => (&mut self.stderr, s),
        };
        let n = part.floor_char_boundary((MAX_PREVIEW - target.len()).min(part.len()));
        target.push_str(&part[..n]);
        self.clipped |= n < part.len();
    }
}
#[derive(Default, Clone)]
pub(crate) struct Mailbox(Arc<Mutex<(Preview, bool)>>);
impl Mailbox {
    pub fn publish(&self, ctx: &Context, delta: Delta<'_>) {
        let wake = {
            let Ok(mut state) = self.0.lock() else { return };
            if state.0.clipped {
                return;
            }
            state.0.append(delta);
            !std::mem::replace(&mut state.1, true)
        };
        if wake {
            ctx.request_repaint_after(Duration::from_millis(33));
        }
    }
    pub fn update(&self, view: &mut Preview) {
        if let Ok(mut state) = self.0.try_lock()
            && std::mem::take(&mut state.1)
        {
            view.clone_from(&state.0);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn coalesces_and_truncates_on_character_boundaries() {
        let ctx = Context::default();
        let mailbox = Mailbox::default();
        let mut view = Preview::default();
        mailbox.publish(&ctx, Delta::Text("a"));
        mailbox.publish(&ctx, Delta::Text(&"🦀".repeat(MAX_PREVIEW)));
        mailbox.update(&mut view);
        assert!(view.clipped && view.text.starts_with("a🦀") && view.text.len() <= MAX_PREVIEW);
        let mut other = Preview::default();
        mailbox.update(&mut other);
        assert!(other.empty());
    }
}
