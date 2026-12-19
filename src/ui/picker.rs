//! The composer and Settings share one model list. A highlight is never a selection.
use super::*;
use crate::{
    Preferences,
    provider::{Model, Provider, effort_name},
};
use std::sync::mpsc;

type ModelList = Result<Vec<String>, String>;
#[derive(Default)]
pub(crate) struct ModelPicker {
    pub(super) default_choice: Option<Model>,
    search: String,
    cursor: Option<Model>,
    loading: Option<mpsc::Receiver<ModelList>>,
    found: Option<ModelList>,
    expanded: Vec<Provider>,
    opened: bool,
    reveal: bool,
}
struct Choice {
    model: Model,
    recent: bool,
    older: bool,
    favorite: bool,
}
fn same(a: &Model, b: &Model) -> bool {
    a.provider == b.provider && a.id == b.id
}

impl ModelPicker {
    fn choices(&self, selected: &Model, locked: bool, prefs: &Preferences) -> Vec<Choice> {
        let mut choices = vec![];
        let q = self.search.trim().to_lowercase();
        let mut providers = vec![selected.provider];
        if !locked {
            for provider in Provider::ACTIVE
                .into_iter()
                .chain(prefs.gateways.iter().map(|m| m.provider))
            {
                if !providers.contains(&provider) {
                    providers.push(provider);
                }
            }
        }
        for provider in providers.into_iter().filter(|p| *p != Provider::Studio) {
            let primary = selected.provider == provider;
            let base = if primary {
                selected.clone()
            } else {
                Model::new(provider)
            };
            let start = choices.len();
            let mut seen = std::collections::HashSet::new();
            let mut add = |id: &str, favorite: bool, recent: bool| {
                let older = provider.older(id);
                if (older && q.is_empty() && !self.expanded.contains(&provider))
                    || !seen.insert(id.to_string())
                {
                    return;
                }
                let model = if primary && id == selected.id {
                    selected.clone()
                } else {
                    base.with_id(id)
                };
                if provider.protocol().is_some() && !prefs.enabled(&model) {
                    return;
                }
                let route = match provider {
                    Provider::OpenAI => "codex chatgpt",
                    _ => "",
                };
                if !q.is_empty()
                    && ![
                        id,
                        model.label(),
                        provider.name(),
                        provider.heading(),
                        route,
                    ]
                    .iter()
                    .any(|s| s.to_lowercase().contains(&q))
                {
                    return;
                }
                choices.push(Choice {
                    model,
                    older,
                    favorite,
                    recent,
                });
            };
            for favorite in prefs
                .favorites
                .iter()
                .filter(|m| m.provider == provider && m.valid())
            {
                add(&favorite.id, true, false);
            }
            for recent in prefs
                .recent
                .iter()
                .filter(|m| m.provider == provider && m.valid())
            {
                add(&recent.id, false, true);
            }
            if primary {
                add(&selected.id, false, false);
            }
            if provider.protocol().is_some() {
                for profile in prefs.gateways.iter().filter(|m| m.provider == provider) {
                    add(&profile.id, false, false);
                }
            } else if provider == Provider::Ollama
                && let Some(Ok(tags)) = &self.found
            {
                for tag in tags {
                    add(tag, false, false);
                }
            } else {
                for id in provider.catalog() {
                    add(id, false, false);
                }
            }
            // A saved favorite, recent or restored model must not promote a retired generation.
            choices[start..].sort_by_key(|v| v.older);
        }
        choices
    }
    fn more_models(
        &mut self,
        ui: &mut Ui,
        provider: Provider,
        selected: &Model,
        search: &Response,
        c: Palette,
        reduced: bool,
    ) {
        let expanded = self.expanded.contains(&provider);
        let (bounds, _) = ui.allocate_exact_size(vec2(ui.available_width(), 28.), Sense::hover());
        let more = row(ui, ("more", provider), bounds, true);
        named_button(
            ui,
            &more,
            if expanded {
                "Fewer models"
            } else {
                "More models"
            },
        );
        let tint = chip(ui, &more, reduced, c);
        icon(
            ui.painter(),
            bounds.left_center() + vec2(17., 0.),
            if expanded { Icon::Down } else { Icon::Right },
            tint,
        );
        text(
            ui.painter(),
            bounds.left_center() + vec2(30., 0.),
            if expanded {
                "Fewer models"
            } else {
                "More models"
            },
            12.,
            tint,
        );
        if !expanded && selected.provider == provider && provider.older(&selected.id) {
            ui.painter().text(
                bounds.right_center() - vec2(10., 0.),
                Align2::RIGHT_CENTER,
                selected.label(),
                FontId::proportional(11.),
                c.muted,
            );
        }
        if more.clicked() {
            if expanded {
                self.expanded.retain(|p| *p != provider);
            } else {
                self.expanded.push(provider);
            }
            search.request_focus();
        }
    }
    fn discover(&mut self, ui: &Ui, r: Rect, c: Palette) {
        let (label, tip) = match (&self.loading, &self.found) {
            (Some(_), _) => ("Loading…", "Checking the local server"),
            (_, Some(Err(e))) => ("Retry listing", e.as_str()),
            (_, Some(Ok(_))) => ("Refresh", "Refresh installed Ollama models"),
            _ => (
                "List models",
                "Find installed models on the local Ollama server",
            ),
        };
        let hit = row(
            ui,
            "discover",
            Rect::from_min_max(r.right_top() - vec2(104., 0.), r.max),
            self.loading.is_none(),
        );
        ui.painter().text(
            r.right_center() + vec2(-10., 2.),
            Align2::RIGHT_CENTER,
            label,
            FontId::proportional(11.5),
            if hit.hovered() { c.ink } else { c.muted },
        );
        named_button(ui, &hit, label);
        if hit.on_hover_text(tip).clicked() {
            self.list_local(ui.ctx());
        }
    }
    #[cfg(test)]
    pub(super) fn simulate_local_tags(&mut self, tags: Vec<String>) {
        self.loading = None;
        self.found = Some(Ok(tags));
    }
    pub(super) fn list_local(&mut self, ctx: &Context) {
        if self.loading.is_some() {
            return;
        }
        self.found = None;
        let (tx, rx) = mpsc::channel();
        self.loading = Some(rx);
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let _ = tx.send(if cfg!(test) {
                Err("Offline".into())
            } else {
                crate::provider::discover_ollama()
            });
            ctx.request_repaint();
        });
    }
    pub(super) fn poll_local(&mut self) -> (bool, Option<&ModelList>) {
        if let Some(rx) = &self.loading {
            match rx.try_recv() {
                Err(mpsc::TryRecvError::Empty) => (),
                result => {
                    self.loading = None;
                    self.found = Some(result.unwrap_or_else(|_| Err("Listing interrupted".into())));
                }
            }
        }
        (self.loading.is_some(), self.found.as_ref())
    }
    fn search_field(&mut self, ui: &mut Ui, c: Palette) -> Response {
        let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 32.), Sense::hover());
        let id = ui.make_persistent_id("model-filter");
        let focused = ui.memory(|m| m.has_focus(id));
        let p = ui.painter();
        if focused {
            p.rect_filled(r.expand(3.), 11., c.muted.gamma_multiply(0.15));
            p.rect(r, 8., c.bg, Stroke::new(1_f32, c.muted), StrokeKind::Inside);
        } else {
            p.rect_filled(r, 8., c.hover);
        }
        let response = ui.put(
            r,
            TextEdit::singleline(&mut self.search)
                .id(id)
                .frame(false)
                .margin(vec2(10., 0.))
                .vertical_align(Align::Center)
                .min_size(r.size())
                .desired_width(f32::INFINITY)
                .font(FontId::proportional(13.))
                .hint_text(RichText::new("Search models").size(13.).color(c.faint)),
        );
        if !self.opened {
            response.request_focus();
        }
        response
    }
    pub(super) fn controls(
        &mut self,
        ui: &mut Ui,
        selected: &Model,
        locked: bool,
        prefs: &mut Preferences,
        height: f32,
        reduced: bool,
    ) -> Option<Model> {
        if locked && selected.provider == Provider::Studio {
            ui.label(selected.provider.instructions());
            return None;
        }
        self.poll_local();
        let c = composer_colors(prefs.light);
        ui.spacing_mut().item_spacing.y = 0.;
        let star = ui.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::D));
        let search = self.search_field(ui, c);
        ui.add_space(4.);
        let choices = self.choices(selected, locked, prefs);
        let q = self.search.trim();
        let browsing = q.is_empty();
        let count = choices.len();
        let mut reveal = std::mem::take(&mut self.reveal) || !self.opened || search.changed();
        self.opened = true;
        let mut at = if search.changed() && !q.is_empty() {
            choices.iter().position(|v| {
                v.model.id.eq_ignore_ascii_case(q) || v.model.label().eq_ignore_ascii_case(q)
            })
        } else {
            let current = if search.changed() {
                selected
            } else {
                self.cursor.as_ref().unwrap_or(selected)
            };
            choices.iter().position(|v| same(&v.model, current))
        }
        .unwrap_or_default();
        let (up, down, enter, moved) = ui.input(|i| {
            (
                i.key_pressed(Key::ArrowUp),
                i.key_pressed(Key::ArrowDown),
                i.key_pressed(Key::Enter),
                i.pointer.delta() != Vec2::ZERO,
            )
        });
        let keyboard = search.has_focus() || search.lost_focus();
        if count > 0 && keyboard && (up || down) {
            at = (at + count + usize::from(down) - usize::from(up)) % count;
            reveal = true;
        }
        if keyboard && enter {
            search.request_focus();
        }
        let mut picked = None;
        let mut toggle = None;
        let mut group = None;
        let mut local_header = false;
        let mut next = at;
        let mut scroll = style::ScrollStyle::floating();
        scroll.bar_width = 5.;
        ui.spacing_mut().scroll = scroll;
        // Keep complete rows on first paint, even when the picker flips up.
        let budget = (height - 106.).clamp(90., 340.);
        let mut rows = 0.;
        let mut section = None;
        let disclosure = |i: usize| {
            let v = &choices[i];
            browsing
                && !v.older
                && matches!(v.model.provider, Provider::Claude | Provider::OpenAI)
                && choices
                    .get(i + 1)
                    .is_none_or(|n| n.older || n.model.provider != v.model.provider)
        };
        for (i, option) in choices.iter().enumerate() {
            let provider = Some(option.model.provider);
            let h = if section == provider { 32. } else { 60. };
            if rows + h > budget {
                break;
            }
            rows += h;
            if disclosure(i) {
                if rows + 28. > budget {
                    break;
                }
                rows += 28.;
            }
            section = provider;
        }
        let list_height = if rows >= 92. && budget - rows >= 8. {
            rows
        } else {
            budget
        };
        ScrollArea::vertical()
            .id_salt("model-list")
            .max_height(list_height)
            .auto_shrink([false, true])
            .show(ui, |ui| {
                let mut visible = Vec::new();
                for (i, option) in choices.iter().enumerate() {
                    let model = &option.model;
                    if Some(model.provider) != group {
                        group = Some(model.provider);
                        let r = heading(ui, model.provider.heading(), c);
                        let route = match model.provider {
                            Provider::OpenAI => "Codex · ChatGPT".into(),
                            Provider::Claude => "Claude Code".into(),
                            Provider::Direct(_) => "Direct · HTTPS".into(),
                            Provider::Api(g) => format!("127.0.0.1:{}", g.port),
                            _ => String::new(),
                        };
                        ui.painter().text(
                            r.right_center() - vec2(10., 0.), Align2::RIGHT_CENTER,
                            route, FontId::proportional(11.), c.muted,
                        );
                        if !local_header && model.provider == Provider::Ollama {
                            self.discover(ui, r, c);
                            local_header = true;
                        }
                    }
                    let (r, _) =
                        ui.allocate_exact_size(vec2(ui.available_width(), 32.), Sense::hover());
                    let key = (model.provider, &model.id);
                    let hit = row(
                        ui,
                        (key, "pick"),
                        Rect::from_min_max(r.min, r.max - vec2(29., 0.)),
                        true,
                    );
                    let bookmark = row(
                        ui,
                        (key, "star"),
                        Rect::from_min_max(r.right_top() - vec2(29., 0.), r.max),
                        true,
                    );
                    hit.widget_info(|| WidgetInfo::selected(WidgetType::SelectableLabel, hit.enabled(), same(selected,model), format!("{} · {}", model.provider.name(), model.label())));
                    bookmark.widget_info(|| WidgetInfo::selected(WidgetType::Checkbox, bookmark.enabled(), option.favorite, format!("Favorite {}", model.label())));
                    focus_ring(ui, &hit);
                    focus_ring(ui, &bookmark);
                    if (moved || hit.clicked() || bookmark.clicked())
                        && !reveal
                        && (hit.hovered() || bookmark.hovered())
                    {
                        next = i;
                    }
                    if i == at && reveal {
                        hit.scroll_to_me_animation(None, style::ScrollAnimation::none());
                    }
                    if hit.clicked() || (i == at && keyboard && enter) {
                        picked = Some(model.clone());
                    }
                    if bookmark.clicked() || (i == at && keyboard && star) {
                        toggle = Some(model.clone());
                    }
                    if ui.is_rect_visible(r) {
                        visible.push((i, r, hit, bookmark));
                    }
                    if disclosure(i) {
                        self.more_models(ui, model.provider, selected, &search, c, reduced);
                    }
                }
                // Resolve the pointer first: the new row lights on this frame,
                // even when the previous highlight came earlier in the list.
                for (i, r, hit, bookmark) in visible {
                    let option = &choices[i];
                    let model = &option.model;
                    let hot = i == next;
                    let t = highlight(ui.ctx(), hit.id, hot, reduced);
                    let p = ui.painter();
                    if t > 0. {
                        p.rect_filled(r, 7., c.hover.gamma_multiply(t));
                    }
                    let checked = same(selected, model);
                    provider_icon(p, r.left_center() + vec2(17., 0.), model.provider, c);
                    let mut job = text::LayoutJob::simple_singleline(
                        model.label().into(),
                        if checked {
                            bold(13.)
                        } else {
                            FontId::proportional(13.)
                        },
                        c.ink,
                    );
                    let detail = if matches!(model.provider,Provider::Direct(_)) {"Direct"} else if matches!(model.provider, Provider::Api(_)) {
                        "API"
                    } else if model.is_fable() {
                        "Max · Pro credits"
                    } else if option.recent && !checked {
                        "Recent"
                    } else { "" };
                    let note = p.text(
                        r.right_center() - vec2(32., 0.), Align2::RIGHT_CENTER,
                        detail, FontId::proportional(11.), c.muted,
                    );
                    job.wrap = text::TextWrapping::truncate_at_width(
                        r.width() - note.width() - if checked { 86. } else { 66. },
                    );
                    let name = p.layout_job(job);
                    let start = r.left_center() + vec2(30., 0.);
                    if checked {
                        icon(
                            p,
                            start + vec2(name.size().x + 13., 0.),
                            Icon::Check,
                            if prefs.light {
                                Color32::from_rgb(18, 128, 72)
                            } else {
                                Color32::from_rgb(74, 222, 128)
                            },
                        );
                    }
                    p.galley(start - vec2(0., name.size().y / 2.), name, c.ink);
                    if model.is_fable() {
                        hit.on_hover_text(format!(
                            "{}\nMax subscription · Pro requires usage credits. Molt checks your plan before sending.",
                            model.id
                        ));
                    } else {
                        hit.on_hover_text(&model.id);
                    }
                    if hot || option.favorite || bookmark.hovered() {
                        let center = r.right_center() - vec2(15., 0.);
                        if bookmark.hovered() {
                            p.rect_filled(
                                Rect::from_center_size(center, Vec2::splat(22.)),
                                6.,
                                c.ink.gamma_multiply(0.07),
                            );
                        }
                        let color = if option.favorite {
                            Color32::from_rgb(229, 160, 13)
                        } else if bookmark.hovered() {
                            c.ink
                        } else {
                            c.faint
                        };
                        icon(p, center, Icon::Star(option.favorite), color);
                        bookmark.on_hover_text(if option.favorite {
                            "Remove from favorites"
                        } else {
                            "Add to favorites"
                        });
                    }
                }
                if count == 0 {
                    ui.add_sized(
                        [ui.available_width(), 36.],
                        Label::new(RichText::new("No matching models").color(c.muted)),
                    );
                }
                if !local_header && selected.provider == Provider::Ollama {
                    let r = heading(ui, "Ollama", c);
                    self.discover(ui, r, c);
                }
            });
        self.cursor = choices.get(next).map(|v| v.model.clone());
        if let Some(m) = toggle {
            if let Some(i) = prefs.favorites.iter().position(|f| same(f, &m)) {
                prefs.favorites.remove(i);
            } else {
                prefs.favorites.push(m.clone());
            }
            self.cursor = Some(m);
            self.reveal = true;
            search.request_focus();
        }
        ui.add_space(4.);
        effort_bar(ui, selected, c, reduced).or(picked)
    }
}
fn highlight(ctx: &Context, id: Id, hot: bool, reduced: bool) -> f32 {
    if reduced {
        return f32::from(hot);
    }
    ctx.animate_bool_with_time_and_easing(
        id.with("fade"),
        hot,
        if hot { 0. } else { 0.18 },
        emath::easing::quadratic_out,
    )
}
fn heading(ui: &mut Ui, label: &str, c: Palette) -> Rect {
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 28.), Sense::hover());
    text(
        ui.painter(),
        r.left_center() + vec2(10., 1.),
        label,
        11.5,
        c.faint,
    );
    r
}
fn effort_bar(ui: &mut Ui, model: &Model, c: Palette, reduced: bool) -> Option<Model> {
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 66.), Sense::hover());
    let p = ui.painter();
    p.hline(r.x_range(), r.top(), Stroke::new(1_f32, c.edge));
    if model.ultracode {
        text(
            p,
            r.min + vec2(10., 16.),
            "All levels available",
            11.5,
            c.accent,
        );
    } else {
        let label = model.profile().map_or_else(
            || "Reasoning effort".into(),
            |profile| format!("Reasoning effort   ·   {}k context", profile.context / 1000),
        );
        text(p, r.min + vec2(10., 16.), &label, 11.5, c.faint);
    }
    let bar = Rect::from_min_max(r.min + vec2(4., 31.), r.max - vec2(4., 2.));
    if model.supports_ultracode() {
        let rect = Rect::from_min_size(r.right_top() + vec2(-104., 3.), vec2(100., 24.));
        let active = model.ultracode;
        let hit = row(ui, "ultracode", rect, true);
        hit.widget_info(|| {
            WidgetInfo::selected(WidgetType::Checkbox, hit.enabled(), active, "Ultracode")
        });
        focus_ring(ui, &hit);
        let tint = chip(ui, &hit, reduced, c);
        let at = rect.left_center() + vec2(16., 0.);
        p.rect_filled(
            Rect::from_center_size(at, vec2(24., 14.)),
            7.,
            if active { c.accent } else { c.faint },
        );
        p.circle_filled(
            at + vec2(if active { 5. } else { -5. }, 0.),
            5.,
            Color32::WHITE,
        );
        text(
            p,
            at + vec2(17., 0.),
            "Ultracode",
            12.,
            if active { c.ink } else { tint },
        );
        if hit.on_hover_text("Let Claude orchestrate autonomous workflows after confirmation. Works with every effort shown, including Max. May use significantly more tokens.").clicked() {
            return Some(Model { ultracode: !active, ..model.clone() });
        }
    }
    let levels = model.efforts();
    if levels.is_empty() {
        text(
            p,
            bar.left_center() + vec2(6., 0.),
            "Set by the model",
            12.5,
            c.muted,
        );
        return None;
    }
    let dark = ui.visuals().dark_mode;
    p.rect_filled(
        bar,
        9.,
        if dark {
            Color32::from_rgb(43, 43, 48)
        } else {
            c.hover
        },
    );
    let track = bar.shrink(2.5);
    let step = (track.width() + 2.) / levels.len() as f32;
    for (i, &level) in levels.iter().enumerate() {
        let rect = Rect::from_min_size(
            track.min + vec2(step * i as f32, 0.),
            vec2(step - 2., track.height()),
        );
        let hit = row(ui, ("effort", level), rect, true);
        let active = level == model.effort;
        hit.widget_info(|| {
            WidgetInfo::selected(
                WidgetType::SelectableLabel,
                hit.enabled(),
                active,
                format!("Reasoning effort: {level}"),
            )
        });
        focus_ring(ui, &hit);
        if active {
            p.rect_filled(
                rect.translate(vec2(0., 1.)),
                6.,
                Color32::from_black_alpha(26),
            );
            p.rect_filled(
                rect,
                6.,
                if dark {
                    Color32::from_rgb(59, 59, 66)
                } else {
                    Color32::WHITE
                },
            );
        }
        let label = match (level, rect.width() < 59.) {
            ("xhigh", true) => "X-high",
            ("medium", true) => "Med",
            ("minimal", true) => "Min",
            _ => effort_name(level),
        };
        let tint = chip_tint(ui, &hit, reduced, c);
        p.text(
            rect.center(),
            Align2::CENTER_CENTER,
            label,
            FontId::proportional(if rect.width() < 67. && level == "xhigh" {
                11.6
            } else {
                12.5
            }),
            if active { c.ink } else { tint },
        );
        if hit.clicked() {
            return Some(Model {
                effort: level.into(),
                ..model.clone()
            });
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn locked_api_chats_never_include_a_different_port_or_the_cli() {
        use crate::provider::{Gateway, Protocol};
        let mut prefs = Preferences::default();
        let g = Gateway {
            protocol: Protocol::Anthropic,
            port: 10001,
        };
        let a = g.model("claude-fable-5-2").unwrap();
        let b = g.model("a-second-model").unwrap();
        let c = Gateway { port: 10002, ..g }.model(&a.id).unwrap();
        prefs.gateways = vec![a.clone(), b.clone(), c.clone()];
        prefs.remember(&c);
        prefs.favorites.push(c.clone());
        let picker = ModelPicker::default();
        let choices = picker.choices(&a, true, &prefs);
        assert_eq!(choices.len(), 2);
        assert_eq!(choices[0].model, a);
        assert_eq!(choices[1].model, b);
        assert!(!a.is_fable() && !a.supports_ultracode() && !a.authorized(None));
        assert!(
            !picker
                .choices(&Model::default(), true, &prefs)
                .iter()
                .any(|v| matches!(v.model.provider, Provider::Api(_)))
        );
        prefs.forget_gateway(&c);
        assert!(
            !picker
                .choices(&a, false, &prefs)
                .iter()
                .any(|v| v.model == c)
        );
    }
    #[test]
    fn versioned_catalog_recents_and_favorites_are_distinct() {
        let mut prefs = Preferences::default();
        let mut selected = Model::default();
        for id in Provider::Claude.catalog() {
            selected = selected.with_id(id);
            assert!(selected.valid());
            assert!(selected.label().contains(char::is_numeric));
            prefs.remember(&selected);
        }
        assert_eq!(prefs.recent.len(), 8);
        let local = Model::new(Provider::Ollama);
        prefs.remember(&local);
        prefs.remember(&selected);
        assert_eq!(prefs.recent.len(), 9);
        assert_eq!(prefs.recent[1], local);
        prefs.favorites.push(prefs.recent[2].clone());
        let saved: Preferences =
            serde_json::from_str(&serde_json::to_string(&prefs).unwrap()).unwrap();
        let mut picker = ModelPicker::default();
        let collapsed = picker.choices(&selected, true, &saved);
        assert_eq!(collapsed.len(), 4);
        assert!(collapsed.iter().all(|v| !v.older));
        picker.expanded.push(Provider::Claude);
        let options = picker.choices(&selected, true, &saved);
        assert_eq!(options.len(), Provider::Claude.catalog().count());
        assert!(options[4].favorite && options[4].older);
        assert!(options[5].recent && options[5].older);
        assert_eq!(options[5].model.id, selected.id);
        assert!(
            options
                .iter()
                .any(|v| v.model.id == "claude-haiku-4-5" && v.model.effort == "auto")
        );
    }
    #[test]
    fn providers_expand_independently_and_search_reaches_hidden_versions() {
        let model = Model::new(Provider::OpenAI);
        let mut picker = ModelPicker::default();
        let prefs = Preferences::default();
        let initial = picker.choices(&model, false, &prefs);
        assert_eq!(initial[0].model.provider, Provider::OpenAI);
        assert!(initial.iter().all(|v| !v.older));
        picker.expanded.push(Provider::OpenAI);
        let open = picker.choices(&model, false, &prefs);
        assert!(open.iter().any(|v| v.model.id == "gpt-6-astra"));
        assert!(
            open.iter()
                .all(|v| !v.older || v.model.provider == Provider::OpenAI)
        );
        picker.search = "Opus 4.7".into();
        assert_eq!(picker.choices(&model, false, &prefs).len(), 1);
        assert!(picker.choices(&model, true, &prefs).is_empty());
    }
    #[test]
    fn ollama_discovery_replaces_examples_without_exposing_other_connections() {
        let picker = ModelPicker {
            found: Some(Ok(vec!["a-local-tag:7b".into()])),
            search: "Ollama".into(),
            ..Default::default()
        };
        let prefs = Preferences::default();
        assert!(picker.choices(&prefs.model, true, &prefs).is_empty());
        let choices = picker.choices(&prefs.model, false, &prefs);
        assert_eq!(choices.len(), 1);
        assert_eq!(choices[0].model.id, "a-local-tag:7b");
        assert_eq!(choices[0].model.provider, Provider::Ollama);
        assert_eq!(choices[0].model.effort, "auto");
    }
    #[test]
    fn restored_alias_is_not_silently_rewritten() {
        let mut data = serde_json::to_value(Preferences::default()).unwrap();
        data.as_object_mut().unwrap().remove("recent");
        data["model"]["id"] = "sonnet".into();
        data["model"]["effort"] = "auto".into();
        let prefs: Preferences = serde_json::from_value(data).unwrap();
        let choices = ModelPicker::default().choices(&prefs.model, true, &prefs);
        assert_eq!(choices[0].model, prefs.model);
        assert_eq!(choices[0].model.label(), "Claude Sonnet (latest)");
        assert!(choices.iter().any(|v| v.model.id == "claude-sonnet-5-5"));
    }
    #[test]
    fn highlight_is_instant_and_fades_then_stops() {
        let ctx = Context::default();
        let frame = |hot, reduced| {
            let mut value = 0.;
            let output = ctx.run(RawInput::default(), |ctx| {
                value = highlight(ctx, Id::new("row"), hot, reduced)
            });
            (
                value,
                output.viewport_output[&ViewportId::ROOT].repaint_delay,
            )
        };
        assert_eq!(frame(false, false).0, 0.);
        assert_eq!(frame(true, false).0, 1.);
        let faded = frame(false, false).0;
        assert!(faded > 0. && faded < 1.);
        for _ in 0..15 {
            frame(false, false);
        }
        assert_eq!(frame(false, false), (0., std::time::Duration::MAX));
        assert_eq!(frame(true, true).0, 1.);
        assert_eq!(frame(false, true).0, 0.);
    }
}
