//! One coalescing mailbox per job. There is no event queue to fill while the UI
//! is asleep. A new job never sees an old producer, even in the same chat.
use crate::agent::Delta;
use eframe::egui::Context;
use std::{
    sync::{Arc, Mutex},
    time::Duration,
};

const MAX_PREVIEW: usize = 64 * 1024;
// Progress must leave room for the final response even if it is clipped.
const MAX_PROGRESS: usize = MAX_PREVIEW / 4;

#[derive(Default, Clone)]
pub(crate) struct Preview {
    pub progress: String,
    pub progress_clipped: bool,
    pub text: String,
    pub stdout: String,
    pub stderr: String,
    pub clipped: bool,
}
impl Preview {
    pub fn empty(&self) -> bool {
        self.progress.is_empty()
            && self.text.is_empty()
            && self.stdout.is_empty()
            && self.stderr.is_empty()
    }
    fn append(&mut self, delta: Delta<'_>) {
        let (target, part, limit, clipped) = match delta {
            Delta::Progress(s) => {
                if !self.progress.is_empty() {
                    if self.progress.len() + 2 >= MAX_PROGRESS {
                        self.progress_clipped = true;
                        return;
                    }
                    self.progress.push_str("\n\n");
                }
                (
                    &mut self.progress,
                    s,
                    MAX_PROGRESS,
                    &mut self.progress_clipped,
                )
            }
            Delta::Text(s) => (
                &mut self.text,
                s,
                MAX_PREVIEW - self.progress.len(),
                &mut self.clipped,
            ),
            Delta::Stdout(s) => (&mut self.stdout, s, MAX_PREVIEW, &mut self.clipped),
            Delta::Stderr(s) => (&mut self.stderr, s, MAX_PREVIEW, &mut self.clipped),
        };
        let n = part.floor_char_boundary(limit.saturating_sub(target.len()).min(part.len()));
        target.push_str(&part[..n]);
        *clipped |= n < part.len();
    }
}
#[derive(Default, Clone)]
pub(crate) struct Mailbox(Arc<Mutex<(Preview, bool)>>);
impl Mailbox {
    pub fn publish(&self, ctx: &Context, delta: Delta<'_>) {
        let wake = {
            let Ok(mut state) = self.0.lock() else { return };
            if state.0.clipped || (state.0.progress_clipped && matches!(delta, Delta::Progress(_)))
            {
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
    fn progress_is_bounded_separately_and_leaves_room_for_the_answer() {
        let ctx = Context::default();
        let mailbox = Mailbox::default();
        let mut view = Preview::default();
        mailbox.publish(&ctx, Delta::Progress("First"));
        mailbox.publish(&ctx, Delta::Progress("Second"));
        mailbox.update(&mut view);
        assert!(!view.empty() && view.text.is_empty());
        assert_eq!(view.progress, "First\n\nSecond");
        mailbox.publish(&ctx, Delta::Progress(&"🦀".repeat(MAX_PROGRESS)));
        mailbox.publish(&ctx, Delta::Text("Answer"));
        mailbox.update(&mut view);
        assert!(view.progress_clipped && !view.clipped);
        assert!(view.progress.len() <= MAX_PROGRESS && view.progress.ends_with('🦀'));
        assert_eq!(view.text, "Answer");
        mailbox.publish(&ctx, Delta::Text(&"a".repeat(MAX_PREVIEW)));
        mailbox.update(&mut view);
        assert!(view.clipped && view.text.len() + view.progress.len() <= MAX_PREVIEW);
    }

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
