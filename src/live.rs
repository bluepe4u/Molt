//! One coalescing mailbox per job. There is no event queue to fill while the UI
//! is asleep. A new job never sees an old producer, even in the same chat.
use crate::agent::Delta;
use eframe::egui::Context;
use std::{
    borrow::Cow,
    sync::{Arc, Mutex},
    time::Duration,
};

const MAX_PREVIEW: usize = 64 * 1024;
// Progress must leave room for the final response even if it is clipped.
const MAX_PROGRESS: usize = MAX_PREVIEW / 4;
// An unfinished line up to this long may stay below newer output from the other
// stream. It wraps to less than the command box even in the smallest window, so
// both remain in view.
const MAX_PINNED: usize = 512;

#[derive(Default, Clone)]
pub(crate) struct Preview {
    pub progress: String,
    pub progress_clipped: bool,
    pub text: String,
    // Finished lines of both streams in the order they arrived, then the line
    // each stream is still writing. The saved result keeps the streams apart.
    pub lines: String,
    pub open: [String; 2],
    pub clipped: bool,
}
impl Preview {
    pub fn empty(&self) -> bool {
        self.progress.is_empty() && self.text.is_empty() && !self.has_output()
    }
    pub fn has_output(&self) -> bool {
        !self.lines.is_empty() || self.open.iter().any(|line| !line.is_empty())
    }
    pub fn output(&self) -> String {
        let mut text = self.lines.clone();
        for line in self.open.iter().filter(|line| !line.is_empty()) {
            if !text.is_empty() && !text.ends_with('\n') {
                text.push('\n');
            }
            text.push_str(line);
        }
        text
    }
}

/// A saved result as its row shows it: redrawn lines keep only their last state,
/// as they did live. Only results of launched scripts, which start with the exit
/// status, are changed. File reads and scripts the person edited stay literal.
pub(crate) fn settled(text: &str) -> Cow<'_, str> {
    if !text.contains('\r')
        || !["exit status: ", "exit code: ", "signal: "]
            .iter()
            .any(|status| text.starts_with(status))
    {
        return text.into();
    }
    let lines = text.split('\n').map(|line| {
        let line = line.trim_end_matches('\r');
        line.rsplit('\r').next().unwrap_or(line)
    });
    lines.collect::<Vec<_>>().join("\n").into()
}

// A trailing CR leaves the line visible until the next character tells us
// whether this is a redraw or the first half of CRLF.
fn append_shell(view: &mut Preview, stream: usize, chunk: &str, redraw: &mut bool) {
    let Preview { lines, open, .. } = view;
    let [out, err] = open;
    let (line, other) = if stream == 0 { (out, err) } else { (err, out) };
    if other.len() > MAX_PINNED {
        lines.push_str(other);
        lines.push('\n');
        other.clear();
    }
    for part in chunk.split_inclusive(['\r', '\n']) {
        let text = part.trim_end_matches(['\r', '\n']);
        if *redraw && !text.is_empty() {
            line.clear();
        }
        *redraw = part.ends_with('\r');
        line.push_str(text);
        if part.ends_with('\n') {
            lines.push_str(line);
            lines.push('\n');
            line.clear();
        }
    }
    // Shift at most once per bounded pipe read, even for many CRLF lines.
    let mut excess = (lines.len() + line.len() + other.len()).saturating_sub(MAX_PREVIEW);
    view.clipped |= excess > 0;
    for text in [lines, line] {
        let cut = text.ceil_char_boundary(excess.min(text.len()));
        text.drain(..cut);
        excess = excess.saturating_sub(cut);
    }
}

#[derive(Default)]
struct Pending {
    preview: Preview,
    redraw: [bool; 2],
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
                append_shell(view, 0, s, &mut self.redraw[0]);
                return;
            }
            Delta::Stderr(s) => {
                append_shell(view, 1, s, &mut self.redraw[1]);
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
    fn shell_redraws_replace_only_their_own_line_and_preserve_split_crlf() {
        let ctx = Context::default();
        let mailbox = Mailbox::default();
        let mut view = Preview::default();
        let mut shown = |delta| {
            mailbox.publish(&ctx, delta);
            mailbox.update(&mut view);
            assert!(!view.clipped);
            view.output()
        };
        shown(Delta::Stdout("header\r\nlong label\r"));
        assert_eq!(shown(Delta::Stderr("error\r")), "header\nlong label\nerror");
        shown(Delta::Stdout("10%\r20%\r"));
        // The finished line joins the log. Each unfinished one stays below it.
        assert_eq!(shown(Delta::Stderr("\nnext")), "header\nerror\n20%\nnext");
        assert_eq!(shown(Delta::Stdout("🦀\r")), "header\nerror\n🦀\nnext");
        assert_eq!(
            shown(Delta::Stdout("\nfinished\n")),
            "header\nerror\n🦀\nfinished\nnext"
        );
    }

    #[test]
    fn new_shell_output_is_never_far_above_the_end_whichever_stream_wrote_it() {
        for swap in [false, true] {
            let ctx = Context::default();
            let mailbox = Mailbox::default();
            let mut view = Preview::default();
            let send = |first: bool, s: &str| {
                mailbox.publish(
                    &ctx,
                    if first == swap {
                        Delta::Stdout(s)
                    } else {
                        Delta::Stderr(s)
                    },
                )
            };
            for noise in ["warn\n".repeat(60), ".".repeat(20_000), "short".into()] {
                send(true, &noise);
                for new in ["new line\n", "partial"] {
                    send(false, new);
                    mailbox.update(&mut view);
                    let output = view.output();
                    let at = output.rfind(new.trim_end()).unwrap();
                    assert!(output.len() - at <= MAX_PINNED + new.len() + 1);
                }
                send(false, "\n");
            }
        }
    }

    #[test]
    fn shell_preview_follows_both_streams_within_64_kib() {
        let ctx = Context::default();
        let mailbox = Mailbox::default();
        let mut view = Preview::default();
        let lines = "line\n".repeat(2000);
        let unbroken = "🦀".repeat(2500);
        mailbox.publish(&ctx, Delta::Stdout(&"a".repeat(MAX_PREVIEW)));
        mailbox.update(&mut view);
        assert!(!view.clipped);
        for i in 0..100 {
            let marker = format!("latest {i}");
            mailbox.publish(&ctx, Delta::Stdout(&lines));
            mailbox.publish(&ctx, Delta::Stdout(&marker));
            mailbox.publish(&ctx, Delta::Stderr(&unbroken));
            mailbox.publish(&ctx, Delta::Stderr(&marker));
            mailbox.update(&mut view);
            let output = view.output();
            assert!(view.clipped);
            // One separator may join the two unfinished lines.
            assert!(output.len() <= MAX_PREVIEW + 1);
            assert!(output.ends_with(&marker) && !output.contains('�'));
            assert!(output.contains(&lines) && output.contains(&unbroken));
            assert_eq!(output.matches(&marker).count(), 2);
        }
        // One endless line alone keeps its end.
        for _ in 0..20 {
            mailbox.publish(&ctx, Delta::Stderr(&unbroken));
        }
        mailbox.publish(&ctx, Delta::Stderr("tail"));
        mailbox.update(&mut view);
        let output = view.output();
        assert!(output.len() <= MAX_PREVIEW + 1 && output.ends_with("🦀tail"));
    }

    #[test]
    fn settled_results_match_the_live_view_and_leave_other_records_literal() {
        for (raw, shown) in [
            ("\r5%\r10%\r100%\n", "100%\n"),
            ("a\r\nb\r\r\n", "a\nb\n"),
            ("old\rnew\r", "new"),
            ("one\n\n東京\r🦀\nend", "one\n\n🦀\nend"),
        ] {
            let ctx = Context::default();
            let mailbox = Mailbox::default();
            let mut view = Preview::default();
            mailbox.publish(&ctx, Delta::Stdout(raw));
            mailbox.update(&mut view);
            assert_eq!(view.output(), shown);
            for status in ["exit status: 0", "exit code: 1", "signal: 9 (SIGKILL)"] {
                assert_eq!(
                    settled(&format!("{status}\n{raw}")),
                    format!("{status}\n{shown}")
                );
            }
            // A read file, or a script the person edited, must not lose text.
            for prefix in ["", "The user edited the script before running it:\n"] {
                let text = format!("{prefix}{raw}");
                assert_eq!(settled(&text), text);
            }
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
