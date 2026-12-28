//! The person's marks in `.moltignore`. A mark stops Molt's own reads and copies.
//! It stops commands only where the system can, so every surface here says which.
use super::View;
use crate::{
    art,
    files::{self, LIST, Private},
    process::confine,
};
use eframe::egui::*;
use std::{
    io::{self, Write},
    path::{Path, PathBuf},
};

fn limit(shut: bool) -> &'static str {
    if shut {
        "Commands can’t open, change or delete it."
    } else {
        "Commands can still open it."
    }
}

/// Why Molt does or does not read a path for the model.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum State {
    Shared,
    /// Listed by its own line, so one click can undo it. True if commands are
    /// kept out as well.
    Listed(bool),
    /// Covered by something wider. The text says by what.
    Covered(String, bool),
}
impl State {
    pub fn of(private: &Private, path: &Path) -> Self {
        let hidden = |name: &std::ffi::OsStr| files::sensitive_name(&name.to_string_lossy());
        let rule = private.rule(path);
        // Commands are kept from what the list names, never from a name Molt guessed.
        let shut = rule.is_some() && confine::known();
        if path.iter().any(hidden) {
            let why = "Always private: the name looks like a credential.";
            Self::Covered(why.into(), shut)
        } else if private.listed(path) {
            Self::Listed(shut)
        } else if let Some(rule) = rule {
            let place = if rule.main {
                " of the main checkout"
            } else {
                ""
            };
            let why = format!(
                "Private: “{}”, line {} of {LIST}{place}.",
                rule.text, rule.line
            );
            Self::Covered(why, shut)
        } else {
            Self::Shared
        }
    }
    /// Names the control for a screen reader and explains it on hover.
    fn label(&self, name: &str) -> String {
        match self {
            Self::Shared => format!("Mark {name} as private"),
            Self::Listed(_) => format!("Stop keeping {name} private"),
            Self::Covered(why, _) => format!("{name}. {why}"),
        }
    }
    fn tip(&self) -> String {
        match self {
            Self::Shared => "Mark as private".into(),
            Self::Listed(shut) => {
                format!(
                    "Private. {}\nClick to stop keeping it private.",
                    limit(*shut)
                )
            }
            Self::Covered(why, shut) => format!("{why}\n{}", limit(*shut)),
        }
    }
}

#[derive(Clone, Debug)]
pub(crate) struct Mark {
    pub path: PathBuf,
    pub folder: bool,
    pub private: bool,
    /// The view to return to.
    pub back: View,
}
impl Mark {
    pub(super) fn describe(&self) -> String {
        let entry = files::private_entry(&self.path, self.folder).unwrap_or_else(|e| e);
        if self.private {
            let commands = if confine::known() {
                "Commands can’t open, change or delete it either, so a tool that needs it fails. What Git has committed stays readable."
            } else {
                "Commands can still open it on this computer: any you approve, any Auto approves, and all of them in Full access."
            };
            format!(
                "Add this line to {LIST} in this project:\n{entry}\n\nMolt leaves it out of its own reads, search, Git reads and new checkpoints, so undo can’t bring it back.\n\n{commands} Text already in a chat and earlier checkpoints stay."
            )
        } else {
            format!(
                "Remove this line from {LIST}:\n{entry}\n\nMolt can then share it with the model, and commands can open it."
            )
        }
    }
    pub(super) fn apply(self, root: &Path) -> Result<View, String> {
        // Also refuses to add to a list that Molt cannot use.
        Private::load(root)?;
        let list = root.join(LIST);
        let old = current(root, &list)?;
        let text = Private::edit(
            old.as_deref().unwrap_or(HEADER),
            &self.path,
            self.folder,
            self.private,
        )?;
        // A new file follows the umask, as in an editor. An old one keeps its mode.
        #[cfg(unix)]
        let tmp = {
            use std::os::unix::fs::PermissionsExt;
            tempfile::Builder::new()
                .permissions(std::fs::Permissions::from_mode(0o666))
                .tempfile_in(root)
        };
        #[cfg(not(unix))]
        let tmp = tempfile::NamedTempFile::new_in(root);
        let mut tmp = tmp.map_err(fail)?;
        tmp.write_all(text.as_bytes()).map_err(fail)?;
        if old.is_some() {
            let mode = list.symlink_metadata().map_err(fail)?.permissions();
            tmp.as_file().set_permissions(mode).map_err(fail)?;
        }
        tmp.as_file().sync_all().map_err(fail)?;
        if current(root, &list)? != old {
            return Err(format!("{LIST} changed meanwhile. Try again."));
        }
        if old.is_some() {
            tmp.persist(&list).map_err(|e| fail(e.error))?;
        } else {
            tmp.persist_noclobber(&list).map_err(|e| fail(e.error))?;
        }
        Ok(self.back)
    }
}
const HEADER: &str = "# Molt leaves these paths out of its own reads and checkpoints.\n# Where the system allows it, commands can’t open them either.\n";
fn fail(e: io::Error) -> String {
    format!("{LIST}: {e}")
}
fn current(root: &Path, list: &Path) -> Result<Option<String>, String> {
    match list.symlink_metadata() {
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        _ => files::read(root, Path::new(LIST), 64 * 1024).map(Some),
    }
}

/// Drawn like the icons in `art.rs`: the same scale and line.
fn padlock(p: &Painter, c: Pos2, closed: bool, color: Color32) {
    let stroke = Stroke::new(1_f32, color);
    let q = |x, y| c + vec2(x, y) * 0.89;
    // An open shackle has swung clear of the body to one side.
    let (body, shackle) = if closed { (0., -3.) } else { (-2., 1.) };
    p.rect_stroke(
        Rect::from_min_max(q(body - 5., -0.5), q(body + 5., 7.)),
        1.6,
        stroke,
        StrokeKind::Middle,
    );
    let points = [
        (0., -0.5),
        (0., -4.),
        (1.5, -6.),
        (4.5, -6.),
        (6., -4.),
        (6., if closed { -0.5 } else { -2.5 }),
    ];
    let line = points.iter().map(|&(x, y)| q(shackle + x, y)).collect();
    p.add(Shape::line(line, stroke));
}
/// A closed lock always shows. An open one appears with the pointer or focus, so a
/// long list stays quiet.
pub(super) fn lock(ui: &Ui, r: Rect, name: &str, state: &State, row: bool, blocked: bool) -> bool {
    let c = art::colors(!ui.visuals().dark_mode);
    let on = !blocked && !matches!(state, State::Covered(..));
    let sense = if on { Sense::click() } else { Sense::hover() };
    let hit = ui.interact(r, ui.id().with(("private", name)), sense);
    crate::ui::named_button(ui, &hit, &state.label(name));
    let hot = hit.hovered() || hit.has_focus();
    if on {
        crate::ui::row_fill(ui, &hit, false);
    }
    if *state != State::Shared {
        let color = if hot { c.ink } else { c.muted };
        padlock(ui.painter(), r.center(), true, color);
    } else if on && (row || hot) {
        let color = if hot { c.ink } else { c.faint };
        padlock(ui.painter(), r.center(), false, color);
    }
    let hit = if on {
        hit.on_hover_cursor(CursorIcon::PointingHand)
    } else {
        hit
    };
    let show = on || *state != State::Shared;
    let hit = if show {
        hit.on_hover_text(state.tip())
    } else {
        hit
    };
    on && hit.clicked()
}
/// The same choice in words, where one file is open. Returns the new setting.
pub(super) fn button(ui: &mut Ui, state: &State, blocked: bool) -> Option<bool> {
    let (label, private) = match state {
        State::Shared => ("Mark as private", true),
        State::Listed(_) => ("Stop keeping private", false),
        State::Covered(..) => return None,
    };
    let clicked = ui.add_enabled(!blocked, Button::new(label)).clicked();
    clicked.then_some(private)
}
pub(super) fn note(ui: &mut Ui, state: &State) {
    let (why, shut) = match state {
        State::Shared => return,
        State::Listed(shut) => ("Private. Molt doesn’t read it for the model.", shut),
        State::Covered(why, shut) => (why.as_str(), shut),
    };
    ui.weak(format!("{why} {}", limit(*shut)));
}
