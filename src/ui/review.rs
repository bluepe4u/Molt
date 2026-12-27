//! Transient desktop drafts. Only the session can consume or replace a proposal.
use super::*;
use eframe::egui::{epaint::text::FontsView, text::LayoutJob};

/// Looks like a space, but a shell may read it as part of a word.
fn lookalike(c: char) -> bool {
    c.is_whitespace() && !matches!(c, ' ' | '\t' | '\n')
}

/// Asks for the color version of the emoji before it. Nobody can see it, so a review
/// accepts it only there and always marks it.
const EMOJI_STYLE: char = '\u{fe0f}';

/// The symbols that can carry `EMOJI_STYLE`, by block. No ordinary letter or digit.
fn emoji(c: char) -> bool {
    matches!(c, '©' | '®' | '‼' | '⁉' | '™' | 'ℹ' | 'Ⓜ' | '〰' | '〽' | '㊗' | '㊙'
        | '\u{2194}'..='\u{21aa}' | '\u{231a}'..='\u{23ff}' | '\u{25aa}'..='\u{27bf}'
        | '\u{2934}'..='\u{2935}' | '\u{2b05}'..='\u{2b55}' | '\u{1f000}'..='\u{1faff}')
}

/// Whether a review shows every character of `text`, drawn or marked. Check the
/// folder and the script separately, so that neither can complete the other.
pub(crate) fn readable(f: &mut FontsView<'_>, font: &FontId, text: &str) -> bool {
    let mut before = None;
    let mut rest = text.chars().peekable();
    while let Some(ch) = rest.next() {
        let shown = match (ch, before) {
            ('\n' | '\t', _) => true,
            // A keycap such as 1️⃣ is a plain character, the style and U+20E3.
            (EMOJI_STYLE, Some('0'..='9' | '#' | '*')) => rest.peek() == Some(&'\u{20e3}'),
            (EMOJI_STYLE, before) => before.is_some_and(emoji),
            _ => f.has_glyph(font, ch),
        };
        if !shown {
            return false;
        }
        before = Some(ch);
    }
    true
}

fn marked(c: char) -> bool {
    lookalike(c) || c == EMOJI_STYLE
}

/// The exact review text. Marked characters get a solid background and nothing
/// is replaced, so selection, copying and screen readers keep every character.
pub(crate) fn literal(text: &str, font: &FontId, c: Palette) -> LayoutJob {
    let mut job = LayoutJob::default();
    for part in text.split_inclusive(marked) {
        let plain = part.trim_end_matches(marked);
        job.append(plain, 0., TextFormat::simple(font.clone(), c.ink));
        if plain.len() < part.len() {
            let mark = TextFormat {
                background: c.accent,
                expand_bg: 0., // Never cover the letters beside it.
                ..TextFormat::simple(font.clone(), c.ink)
            };
            job.append(&part[plain.len()..], 0., mark);
        }
    }
    job
}

/// Says in words what the marks in `literal` mean. Nothing for ordinary text.
pub(crate) fn marked_note(ui: &mut Ui, text: &str, c: Palette) {
    let mut say = |note: String| {
        ui.add(
            Label::new(RichText::new(note).color(c.accent))
                .wrap()
                .selectable(true),
        );
    };
    let spaces: std::collections::BTreeSet<char> =
        text.chars().filter(|&ch| lookalike(ch)).collect();
    if !spaces.is_empty() {
        let names: Vec<_> = spaces
            .iter()
            .map(|&ch| format!("U+{:04X}", u32::from(ch)))
            .collect();
        say(format!(
            "Marked: not ordinary spaces ({}). The shell may read them differently.",
            names.join(", ")
        ));
    }
    if text.contains(EMOJI_STYLE) {
        say("Marked: invisible emoji styling (U+FE0F). The shell receives it too.".into());
    }
}

#[derive(Clone, Default)]
pub(crate) struct ReviewDraft {
    call: usize,
    reason: String,
    script: Option<String>,
}

impl Molt {
    pub(super) fn approval(&mut self, ui: &mut Ui, hints: &[Risk], r: Rect) {
        let c = self.palette();
        let blocked = self.workspace_locked() || self.writer();
        let active = self.dialog.is_none() && self.bench.confirm.is_none();
        let chat = &mut self.chats[&self.active];
        let request = chat.session.review().unwrap();
        let call = request.call;
        let draft = &mut chat.review;
        if draft.call != call {
            *draft = ReviewDraft {
                call,
                ..Default::default()
            };
        }
        let editing = draft.script.is_some();
        let review_id = ("review", self.active, call, editing);
        let editor_id = Id::new(("edit-script", self.active, call));
        let cwd = chat.session.cwd().to_str().expect("validated review path");
        let p = ui.painter();
        p.rect(
            r,
            16.,
            c.raised,
            Stroke::new(1_f32, c.accent.gamma_multiply(0.55)),
            StrokeKind::Inside,
        );
        icon(p, r.left_top() + vec2(24., 23.), Icon::Shield, c.accent);
        let heading = if editing {
            "Edit script"
        } else if request.edited {
            "Run edited script?"
        } else {
            "Run this command?"
        };
        let mut header = space(
            ui,
            Rect::from_min_max(r.min + vec2(42., 4.), r.right_top() + vec2(-16., 42.)),
        );
        header.with_layout(Layout::left_to_right(Align::Center), |ui| {
            ui.label(RichText::new(heading).size(14.).color(c.ink));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.add(
                    Label::new(
                        RichText::new(format!("{SHELL}   ·   {} s limit", request.timeout_s))
                            .size(13.)
                            .color(if request.timeout_s > 1800 {
                                c.accent
                            } else {
                                c.muted
                            }),
                    )
                    .selectable(true),
                );
            });
        });
        let body = Rect::from_min_max(
            r.min + vec2(12., 40.),
            r.max - vec2(12., if editing { 76. } else { 98. }),
        );
        ui.painter().rect_filled(body, 9., c.side);
        let font = FontId::monospace(13.);
        let readable =
            ui.fonts_mut(|f| readable(f, &font, cwd) && readable(f, &font, &request.command));
        let mut area = space(ui, body.shrink2(vec2(8., 5.)));
        ScrollArea::vertical()
            .id_salt(review_id)
            .show_named(&mut area, "command review", |ui| {
                ui.spacing_mut().item_spacing.y = 3.;
                if request.timeout_s > 1800 {
                    ui.label(
                        RichText::new("Long timeout · over 30 minutes")
                            .strong()
                            .color(c.accent),
                    );
                }
                if request.without_checkpoint {
                    ui.colored_label(
                        c.accent,
                        "This folder isn’t a Git root. No checkpoint will be saved.",
                    );
                }
                if let Some(reason) = chat.session.review_reason() {
                    ui.add(
                        Label::new(RichText::new(format!("Needs you · {reason}")).color(c.accent))
                            .wrap()
                            .selectable(true),
                    );
                }
                if let Some(script) = &mut draft.script {
                    let edit = ui.add(
                        TextEdit::multiline(script)
                            .id(editor_id)
                            .font(font)
                            .desired_width(f32::INFINITY)
                            .desired_rows(6),
                    );
                    named_input(edit, "Edit script");
                } else {
                    marked_note(ui, &format!("{cwd}{}", request.command), c);
                    for (label, text) in [("Working directory", cwd), ("Script", &request.command)]
                    {
                        if label == "Script" {
                            risk_chips(ui, hints);
                        }
                        ui.label(RichText::new(label).size(12.).color(c.muted));
                        ui.add(Label::new(literal(text, &font, c)).wrap().selectable(true));
                        ui.add_space(4.);
                    }
                }
            });
        let mut controls = space(
            ui,
            Rect::from_min_max(r.left_bottom() + vec2(14., -48.), r.max - vec2(12., 8.)),
        );
        let mut deny = false;
        let mut retry = false;
        let mut edit = false;
        let mut cancel = false;
        let mut save = false;
        let mut run = false;
        let mut actions = space(
            ui,
            Rect::from_min_max(
                body.left_bottom() + vec2(2., 3.),
                r.right_bottom() - vec2(12., 48.),
            ),
        );
        let valid = draft
            .script
            .as_deref()
            .is_some_and(crate::agent::reviewable_script);
        actions.push_id(review_id, |ui| {
            ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                if editing {
                    ui.weak(if valid {
                        "Saving returns to review. Nothing runs yet."
                    } else {
                        "Use 1–8192 bytes, no blank script or hidden controls."
                    });
                } else {
                    let width = ui.available_width() - 144. - ui.spacing().item_spacing.x;
                    let field = ui.add_sized(
                        [width, 30.],
                        TextEdit::singleline(&mut draft.reason)
                            .id(Id::new((review_id, "reason")))
                            .hint_text("Reason to send to the provider")
                            .return_key(None),
                    );
                    named_input(field, "Reason for denial");
                    let send = ui.add_enabled(
                        active && !draft.reason.trim().is_empty(),
                        Button::new("Deny and continue").min_size(vec2(144., 30.)),
                    );
                    focus_ring(ui, &send);
                    retry = send.clicked();
                }
            });
        });
        controls.push_id(("buttons", review_id), |ui| {
            ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                if !editing {
                    let width =
                        ui.available_width() - 62. - 56. - 96. - 3. * ui.spacing().item_spacing.x;
                    let (note_rect, _) = ui.allocate_exact_size(vec2(width, 34.), Sense::hover());
                    let note = if blocked {
                        "Folder busy · wait for writer."
                    } else if !readable {
                        "Unsupported characters. Run disabled."
                    } else if request.without_checkpoint {
                        "No checkpoint · output shared."
                    } else if chat.checkpoint {
                        "Checkpoint on · output shared."
                    } else {
                        "Output is sent to the provider."
                    };
                    space(ui, note_rect)
                        .add(Label::new(RichText::new(note).size(12.).color(c.muted)).wrap());
                }
                let reject = ui.add_sized([62., 34.], Button::new("Deny"));
                if active
                    && (ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::F6)) || self.focus)
                {
                    self.focus = false;
                    reject.request_focus();
                }
                focus_ring(ui, &reject);
                deny = reject.clicked();
                if editing {
                    let back = ui.add_sized([88., 34.], Button::new("Cancel edit"));
                    focus_ring(ui, &back);
                    cancel = back.clicked();
                    let submit = ui.add_enabled(
                        active && valid,
                        Button::new("Save for review").min_size(vec2(116., 34.)),
                    );
                    focus_ring(ui, &submit);
                    save = submit.clicked();
                } else {
                    let change = ui.add_sized([56., 34.], Button::new("Edit"));
                    focus_ring(ui, &change);
                    edit = change.clicked();
                    let allow = ui.add_enabled(
                        active && !blocked && readable,
                        panels::primary("Run once", self.prefs.light).min_size(vec2(96., 34.)),
                    );
                    focus_ring(ui, &allow);
                    run = allow.clicked();
                }
            });
        });
        if !active {
            return;
        }
        if deny {
            self.stop();
        } else if retry {
            let next = chat.session.deny_with(call, &draft.reason);
            *draft = Default::default();
            if let Some(job) = next {
                self.launch(ui.ctx(), self.active, job);
            } else {
                self.focus = true;
                self.dirty();
            }
        } else if edit {
            draft.script = Some(request.command.clone());
            ui.memory_mut(|m| m.request_focus(editor_id));
            ui.ctx().request_repaint();
        } else if cancel {
            draft.script = None;
            self.focus = true;
            ui.ctx().request_repaint();
        } else if save && let Some(script) = draft.script.take() {
            if let Err(message) = chat.session.edit(call, script) {
                self.warning = Some(message);
            }
            self.focus = true;
            ui.ctx().request_repaint();
        } else if run
            && !blocked
            && readable
            && let Some(job) = chat.session.approve(call)
        {
            *draft = Default::default();
            self.launch(ui.ctx(), self.active, job);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_blank_character_is_refused_or_marked_in_a_review() {
        let ctx = Context::default();
        crate::art::fonts(&ctx);
        let font = FontId::monospace(8.);
        let _ = ctx.run(Default::default(), |ctx| {
            ctx.fonts_mut(|f| {
                // Every character that leaves Run once enabled, except the plain ones.
                // It follows an emoji, because a style character is accepted only there.
                // Past U+FFFF only the fonts' own tables can add one.
                let table = f.fonts.font(&font.family).characters().clone();
                let shown: Vec<char> = ('!'..='\u{ffff}')
                    .chain(table.into_keys().filter(|&c| c > '\u{ffff}'))
                    .filter(|c| readable(f, &font, &format!("⚠{c}")))
                    .filter(|c| crate::agent::reviewable_script(&format!("⚠{c}")))
                    .collect();
                let mut marked = String::new();
                for part in shown.chunks(500) {
                    let text = part.iter().collect();
                    let galley = f.layout_no_wrap(text, font.clone(), Color32::WHITE);
                    for glyph in galley.rows.iter().flat_map(|row| &row.glyphs) {
                        let unseen = glyph.uv_rect.is_nothing() || glyph.chr == EMOJI_STYLE;
                        assert_eq!(unseen, super::marked(glyph.chr), "{:?}", glyph.chr);
                        if unseen {
                            assert!(glyph.advance_width > 1., "{:?} has no mark", glyph.chr);
                            marked.push(glyph.chr);
                        }
                    }
                }
                assert!(shown.len() > 5_000, "only {} characters", shown.len());
                for c in ['\u{a0}', '\u{2003}', '\u{202f}', '\u{3000}', EMOJI_STYLE] {
                    assert!(marked.contains(c), "{c:?} was not checked");
                }
            });
        });
    }

    #[test]
    fn marks_keep_the_exact_text_and_cover_only_what_nobody_can_see() {
        let c = crate::art::colors(false);
        for text in [
            "",
            "echo a b\tc\n",
            "echo\u{a0}a",
            "\u{3000}\u{2003}x \u{a0}",
            "東京　駅",
            "echo ⚠\u{fe0f}\u{a0}1\u{fe0f}\u{20e3} a\u{fe0f}",
        ] {
            let job = literal(text, &FontId::monospace(13.), c);
            assert_eq!(job.text, text);
            let mut end = 0;
            for section in &job.sections {
                assert_eq!(section.byte_range.start, end);
                end = section.byte_range.end;
                let marked = section.format.background != Color32::TRANSPARENT;
                for ch in text[section.byte_range.clone()].chars() {
                    assert_eq!(marked, super::marked(ch), "{text:?} {ch:?}");
                }
            }
            assert_eq!(end, text.len());
        }
    }

    #[test]
    fn an_emoji_style_character_is_accepted_only_where_it_belongs() {
        let ctx = Context::default();
        crate::art::fonts(&ctx);
        let font = FontId::monospace(13.);
        let _ = ctx.run(Default::default(), |ctx| {
            ctx.fonts_mut(|f| {
                // Every emoji that Unicode 16 lists with U+FE0F and the review font can draw.
                let mut drawn = 0;
                for c in STYLED.chars() {
                    assert!(emoji(c), "{c:?}");
                    let text = format!("echo \"{c}\u{fe0f} x\"");
                    let has = f.has_glyph(&font, c);
                    assert_eq!(readable(f, &font, &text), has, "{c:?}");
                    drawn += usize::from(has);
                }
                assert_eq!((STYLED.chars().count(), drawn), (207, 195));
                for c in "0123456789#*".chars() {
                    assert!(readable(f, &font, &format!("{c}\u{fe0f}\u{20e3}")));
                    assert!(!readable(f, &font, &format!("{c}\u{fe0f}")));
                    assert!(!readable(f, &font, &format!("{c}\u{fe0f}⚠")));
                }
                for text in [
                    "\u{fe0f}",
                    "\u{fe0f}⚠",
                    "rm\u{fe0f} x",
                    "echo \u{fe0f}",
                    "echo\n\u{fe0f}",
                    "東\u{fe0f}",
                    "-\u{fe0f}",
                    "\u{3000}\u{fe0f}",
                    "a\u{fe0f}\u{20e3}",
                    "⚠\u{fe0f}\u{fe0f}",
                    // Other characters nobody can see stay refused, also after an emoji.
                    "⚠\u{fe0e}",
                    "⚠\u{fe00}",
                    "⚠\u{e0100}",
                    "🏴\u{e0067}\u{e007f}",
                ] {
                    assert!(!readable(f, &font, text), "{text:?}");
                }
            });
        });
        // The session refuses these before any review, in every mode.
        for text in [
            "👨\u{200d}💻",
            "❤\u{fe0f}\u{200d}🔥",
            "⚠\u{202e}",
            "⚠\u{2060}",
        ] {
            assert!(!crate::agent::reviewable_script(text), "{text:?}");
        }
    }

    const STYLED: &str = "\
        ©®‼⁉™ℹ↔↕↖↗↘↙↩↪⌨⏏⏭⏮⏯⏱⏲⏸⏹⏺Ⓜ▪▫▶◀◻◼☀☁☂☃☄☎☑☘☝☠☢\
        ☣☦☪☮☯☸☹☺♀♂♟♠♣♥♦♨♻♾⚒⚔⚕⚖⚗⚙⚛⚜⚠⚧⚰⚱⛈⛏⛑⛓⛩⛰⛱⛴⛷⛸⛹✂\
        ✈✉✌✍✏✒✔✖✝✡✳✴❄❇❣❤➡⤴⤵⬅⬆⬇〰〽㊗㊙🅰🅱🅾🅿🈂🈷🌡🌤🌥🌦🌧🌨🌩🌪🌫🌬\
        🌶🍽🎖🎗🎙🎚🎛🎞🎟🏋🏌🏍🏎🏔🏕🏖🏗🏘🏙🏚🏛🏜🏝🏞🏟🏳🏵🏷🐿👁📽🕉🕊🕯🕰🕳🕴🕵🕶🕷🕸🕹\
        🖇🖊🖋🖌🖍🖐🖥🖨🖱🖲🖼🗂🗃🗄🗑🗒🗓🗜🗝🗞🗡🗣🗨🗯🗳🗺🛋🛍🛎🛏🛠🛡🛢🛣🛤🛥🛩🛰🛳";
}
