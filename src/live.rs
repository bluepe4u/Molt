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
}

// A trailing CR leaves the last line visible until the next character tells
// us whether this is a redraw or the first half of CRLF.
fn append_shell(output: &mut String, chunk: &str, redraw: &mut bool) -> bool {
    for part in chunk.split_inclusive('\r') {
        let text = part.trim_end_matches('\r');
        if *redraw && !text.is_empty() && !text.starts_with('\n') {
            output.truncate(output.rfind('\n').map_or(0, |i| i + 1));
        }
        *redraw = part.ends_with('\r');
        output.push_str(text);
    }
    // Shift at most once per bounded pipe read, even for many CRLF lines.
    if output.len() <= MAX_PREVIEW {
        return false;
    }
    output.drain(..output.ceil_char_boundary(output.len() - MAX_PREVIEW));
    true
}

#[derive(Default)]
struct Pending {
    preview: Preview,
    stdout_cr: bool,
    stderr_cr: bool,
    dirty: bool,
}
impl Pending {
    fn append(&mut self, delta: Delta<'_>) {
        let view = &mut self.preview;
        let (target, part, limit, clipped) = match delta {
            Delta::Progress(s) => {
                if !view.progress.is_empty() {
                    if view.progress.len() + 2 >= MAX_PROGRESS {
                        view.progress_clipped = true;
                        return;
                    }
                    view.progress.push_str("\n\n");
                }
                (
                    &mut view.progress,
                    s,
                    MAX_PROGRESS,
                    &mut view.progress_clipped,
                )
            }
            Delta::Text(s) => (
                &mut view.text,
                s,
                MAX_PREVIEW - view.progress.len(),
                &mut view.clipped,
            ),
            Delta::Stdout(s) => {
                view.clipped |= append_shell(&mut view.stdout, s, &mut self.stdout_cr);
                return;
            }
            Delta::Stderr(s) => {
                view.clipped |= append_shell(&mut view.stderr, s, &mut self.stderr_cr);
                return;
            }
        };
        let n = part.floor_char_boundary(limit.saturating_sub(target.len()).min(part.len()));
        target.push_str(&part[..n]);
        *clipped |= n < part.len();
    }
}

#[derive(Default, Clone)]
pub(crate) struct Mailbox(Arc<Mutex<Pending>>);
impl Mailbox {
    pub fn publish(&self, ctx: &Context, delta: Delta<'_>) {
        let wake = {
            let Ok(mut state) = self.0.lock() else { return };
            if (state.preview.clipped && matches!(delta, Delta::Text(_) | Delta::Progress(_)))
                || (state.preview.progress_clipped && matches!(delta, Delta::Progress(_)))
            {
                return;
            }
            state.append(delta);
            !std::mem::replace(&mut state.dirty, true)
        };
        if wake {
            ctx.request_repaint_after(Duration::from_millis(33));
        }
    }
    pub fn update(&self, view: &mut Preview) {
        if let Ok(mut state) = self.0.try_lock()
            && std::mem::take(&mut state.dirty)
        {
            view.clone_from(&state.preview);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn shell_redraws_replace_only_the_current_line_and_preserve_split_crlf() {
        let ctx = Context::default();
        let mailbox = Mailbox::default();
        let mut view = Preview::default();
        mailbox.publish(&ctx, Delta::Stdout("header\r\nlong label\r"));
        mailbox.publish(&ctx, Delta::Stderr("error\r"));
        mailbox.update(&mut view);
        assert_eq!(view.stdout, "header\nlong label");
        assert_eq!(view.stderr, "error");

        mailbox.publish(&ctx, Delta::Stdout("10%\r20%\r"));
        mailbox.publish(&ctx, Delta::Stderr("\nnext"));
        mailbox.publish(&ctx, Delta::Stdout("🦀\r"));
        mailbox.update(&mut view);
        assert_eq!(view.stdout, "header\n🦀");
        assert_eq!(view.stderr, "error\nnext");
        mailbox.publish(&ctx, Delta::Stdout("\nfinished"));
        mailbox.update(&mut view);
        assert_eq!(view.stdout, "header\n🦀\nfinished");
        assert!(!view.clipped);
    }

    #[test]
    fn shell_previews_follow_both_streams_within_64_kib_each() {
        let ctx = Context::default();
        let mailbox = Mailbox::default();
        let mut view = Preview::default();
        let lines = "line\n".repeat(2000);
        let unbroken = "🦀".repeat(2500);
        mailbox.publish(&ctx, Delta::Stdout(&"a".repeat(MAX_PREVIEW)));
        mailbox.update(&mut view);
        assert!(!view.clipped);
        for i in 0..100 {
            mailbox.publish(&ctx, Delta::Stdout(&lines));
            mailbox.publish(&ctx, Delta::Stderr(&unbroken));
            let marker = format!("latest {i}");
            mailbox.publish(&ctx, Delta::Stdout(&marker));
            mailbox.publish(&ctx, Delta::Stderr(&marker));
            mailbox.update(&mut view);
            assert!(view.clipped);
            for stream in [&view.stdout, &view.stderr] {
                assert!(stream.len() <= MAX_PREVIEW);
                assert!(stream.ends_with(&marker));
                assert!(!stream.contains('�'));
            }
            assert!(view.stdout.contains(&lines) && view.stderr.contains(&unbroken));
        }
    }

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
