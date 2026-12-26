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
    browse_height: Option<f32>,
    pub(super) plan: Option<Vec<(String, String)>>,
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
    name: String,
    recent: bool,
    older: bool,
    favorite: bool,
}
fn same(a: &Model, b: &Model) -> bool {
    a.provider == b.provider && a.id == b.id
}

pub(super) fn route_name(provider: Provider) -> String {
    match provider {
        Provider::OpenAI => "ChatGPT plan".into(),
        Provider::Direct(p) => format!("{} · Direct HTTPS", p.name()),
        Provider::Api(g) => format!("{} · Gateway :{}", g.protocol.name(), g.port),
        _ => provider.name().into(),
    }
}

impl ModelPicker {
    fn choices(&self, selected: &Model, locked: bool, prefs: &Preferences) -> Vec<Choice> {
        let mut choices = vec![];
        let q = self.search.trim().to_lowercase();
        let mut providers = vec![selected.provider];
        if !locked {
            // Keep configured models above built-in catalogs and local examples.
            for provider in prefs
                .gateways
                .iter()
                .map(|m| m.provider)
                .chain(Provider::ACTIVE)
            {
                if !providers.contains(&provider) {
                    providers.push(provider);
                }
            }
        }
        for provider in providers.into_iter().filter(|p| !p.retired()) {
            let primary = selected.provider == provider;
            let base = if primary {
                selected.clone()
            } else {
                Model::new(provider)
            };
            let route = route_name(provider);
            let start = choices.len();
            if provider == Provider::OpenAI
                && let Some(list) = &self.plan
            {
                for (id, name) in list {
                    if !q.is_empty()
                        && ![id.as_str(), name.as_str(), "chatgpt plan"]
                            .iter()
                            .any(|v| v.to_lowercase().contains(&q))
                    {
                        continue;
                    }
                    let model = base.with_id(id);
                    choices.push(Choice {
                        favorite: prefs.favorites.iter().any(|f| same(f, &model)),
                        recent: prefs.recent.iter().any(|f| same(f, &model)),
                        model,
                        name: name.clone(),
                        older: false,
                    });
                }
                continue;
            }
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
                let name = model.label();
                if !q.is_empty()
                    && ![
                        id,
                        provider.name(),
                        provider.heading(),
                        name,
                        &route,
                        match provider {
                            Provider::OpenAI => "chatgpt subscription plan",
                            Provider::ClaudeCode => "subscription cli",
                            Provider::Ollama => "local",
                            Provider::Direct(_) => "direct api",
                            Provider::Api(_) => "api gateway",
                            _ => "",
                        },
                    ]
                    .iter()
                    .any(|s| s.to_lowercase().contains(&q))
                {
                    return;
                }
                choices.push(Choice {
                    name: name.to_owned(),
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
        named_input(response, "Search models")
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
        if locked && selected.provider.retired() {
            ui.label(selected.provider.instructions());
            return None;
        }
        self.poll_local();
        let c = colors(prefs.light);
        ui.spacing_mut().item_spacing.y = 0.;
        let star = ui.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::D));
        let search = self.search_field(ui, c);
        ui.add_space(4.);
        let choices = self.choices(selected, locked, prefs);
        let q = self.search.trim();
        let browsing = q.is_empty();
        let count = choices.len();
        let keyboard = self.opened && (search.has_focus() || search.lost_focus());
        let mut reveal = std::mem::take(&mut self.reveal) || !self.opened || search.changed();
        self.opened = true;
        let mut at = if search.changed() && !q.is_empty() {
            choices.iter().position(|v| {
                v.model.id.eq_ignore_ascii_case(q)
                    || v.model.label().eq_ignore_ascii_case(q)
                    || v.name.eq_ignore_ascii_case(q)
            })
        } else {
            let current = if search.changed() {
                selected
            } else {
                self.cursor.as_ref().unwrap_or(selected)
            };
            choices.iter().position(|v| same(&v.model, current))
        };
        if browsing {
            at = at.or_else(|| choices.iter().position(|v| same(&v.model, selected)));
        }
        // The current model can be hidden, usually behind More models. Highlight
        // nothing then, so Enter keeps it instead of taking the first visible row.
        if !browsing || !prefs.enabled(selected) {
            at = at.or(Some(0));
        }
        let (up, down, enter, moved) = ui.input(|i| {
            (
                i.key_pressed(Key::ArrowUp),
                i.key_pressed(Key::ArrowDown),
                i.key_pressed(Key::Enter),
                i.pointer.delta() != Vec2::ZERO,
            )
        });
        if count > 0 && keyboard && (up || down) {
            at = Some(match at {
                Some(at) => (at + count + usize::from(down) - usize::from(up)) % count,
                None if down => 0,
                None => count - 1,
            });
            reveal = true;
        }
        let mut picked = None;
        if keyboard && enter {
            search.request_focus();
            if at.is_none() {
                picked = Some(selected.clone());
            }
        }
        let mut toggle = None;
        let mut group = None;
        let mut local_header = false;
        let mut next = at;
        let mut scroll = style::ScrollStyle::floating();
        scroll.bar_width = 5.;
        ui.spacing_mut().scroll = scroll;
        // Keep complete rows on first paint, even when the picker flips up.
        let has_effort = prefs.enabled(selected) && !selected.efforts().is_empty();
        let fixed = 36. + if has_effort { 70. } else { 0. };
        let budget = (height - fixed).max(60.);
        let mut rows = 0.;
        let mut section = None;
        let disclosure = |i: usize| {
            let v = &choices[i];
            browsing
                && !v.older
                && matches!(v.model.provider, Provider::ClaudeCode | Provider::OpenAI)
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
        // An upward-opening menu must not move the search field under the pointer
        // as the query narrows. Size it from the unfiltered list, not each result.
        if browsing {
            self.browse_height = Some(rows.max(60.));
        }
        let list_height = self.browse_height.unwrap_or(budget).min(budget);
        ScrollArea::vertical()
            .id_salt("model-list")
            .max_height(list_height)
            .min_scrolled_height(list_height)
            .auto_shrink([false, false])
            .show_named(ui, "models", |ui| {
                let mut visible = Vec::new();
                for (i, option) in choices.iter().enumerate() {
                    let model = &option.model;
                    if Some(model.provider) != group {
                        group = Some(model.provider);
                        let r = heading(ui, model.provider, c);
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
                    hit.widget_info(|| {
                        WidgetInfo::selected(
                            WidgetType::SelectableLabel,
                            hit.enabled(),
                            same(selected, model),
                            format!("{} · {}", route_name(model.provider), option.name),
                        )
                    });
                    bookmark.widget_info(|| {
                        WidgetInfo::selected(
                            WidgetType::Checkbox,
                            bookmark.enabled(),
                            option.favorite,
                            format!("Favorite {}", option.name),
                        )
                    });
                    focus_ring(ui, &hit);
                    focus_ring(ui, &bookmark);
                    let pointed = (moved || hit.clicked() || bookmark.clicked())
                        && !reveal
                        && (hit.hovered() || bookmark.hovered());
                    if hit.gained_focus() || bookmark.gained_focus() || pointed {
                        next = Some(i);
                    }
                    if at == Some(i) && reveal {
                        hit.scroll_to_me_animation(None, style::ScrollAnimation::none());
                    }
                    if hit.clicked() || (at == Some(i) && keyboard && enter) {
                        picked = Some(model.clone());
                    }
                    if bookmark.clicked() || (at == Some(i) && keyboard && star) {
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
                    let hot = next == Some(i);
                    let t = highlight(ui.ctx(), hit.id, hot, reduced);
                    let p = ui.painter();
                    if t > 0. {
                        p.rect_filled(r, 7., c.hover.gamma_multiply(t));
                    }
                    let checked = same(selected, model);
                    let mut job = text::LayoutJob::simple_singleline(
                        option.name.clone(),
                        FontId::proportional(type_scale::BODY),
                        if checked || hot { c.ink } else { c.label },
                    );
                    let detail = if model.provider == Provider::Ollama {
                        match &self.found {
                            Some(Ok(tags)) if tags.contains(&model.id) => "Listed",
                            Some(Ok(_)) => "Not listed",
                            _ if Provider::Ollama.catalog().any(|id| id == model.id) => "Example",
                            _ => "Unverified",
                        }
                    } else if option.recent && !checked {
                        "Recent"
                    } else {
                        ""
                    };
                    let note = p.text(
                        r.right_center() - vec2(32., 0.),
                        Align2::RIGHT_CENTER,
                        detail,
                        FontId::proportional(11.),
                        c.muted,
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
                    hit.on_hover_text(format!("{}\n{}", model.id, route_name(model.provider)));
                    if hot || option.favorite || bookmark.hovered() || bookmark.has_focus() {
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
                        Label::new(
                            RichText::new(if browsing && locked {
                                "No models configured for this connection"
                            } else {
                                "No matching models"
                            })
                            .color(c.muted),
                        ),
                    );
                }
                if !local_header && selected.provider == Provider::Ollama {
                    let r = heading(ui, Provider::Ollama, c);
                    self.discover(ui, r, c);
                }
            });
        self.cursor = next.and_then(|i| choices.get(i)).map(|v| v.model.clone());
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
        if has_effort {
            ui.add_space(4.);
            return effort_bar(ui, selected, c, reduced).or(picked);
        }
        picked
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
fn heading(ui: &mut Ui, provider: Provider, c: Palette) -> Rect {
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 28.), Sense::hover());
    let p = ui.painter();
    provider_icon(p, r.left_center() + vec2(15., 0.), provider, c);
    let (title, note) = match provider {
        Provider::ClaudeCode => ("Claude Code plan", "Official CLI · Plan usage".into()),
        Provider::OpenAI => ("ChatGPT plan", "Native · Plan usage".into()),
        Provider::Ollama => ("Ollama · Local", String::new()),
        Provider::Direct(_) => (provider.name(), "Direct HTTPS · API billing".into()),
        Provider::Api(g) => (
            provider.name(),
            format!("Gateway :{} · API billing", g.port),
        ),
        _ => unreachable!("retired providers have no picker rows"),
    };
    p.text(
        r.left_center() + vec2(30., 0.),
        Align2::LEFT_CENTER,
        title,
        FontId::proportional(12.5),
        c.ink,
    );
    p.text(
        r.right_center() - vec2(10., 0.),
        Align2::RIGHT_CENTER,
        note,
        FontId::proportional(11.5),
        c.muted,
    );
    r
}

pub(super) const MANAGE_HEIGHT: f32 = 34.;
pub(super) fn manage(ui: &mut Ui, locked: bool, c: Palette) -> bool {
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), MANAGE_HEIGHT), Sense::hover());
    let hit = row(ui, "manage-models", r, true);
    named_button(ui, &hit, "Manage models");
    if locked {
        ui.ctx().accesskit_node_builder(hit.id, |node| {
            node.set_description("Provider locked for this chat")
        });
    }
    let p = ui.painter();
    p.hline(r.x_range(), r.top(), Stroke::new(1_f32, c.edge));
    if hit.hovered() {
        p.rect_filled(r, 7., c.hover);
    }
    icon(p, r.left_center() + vec2(15., 0.), Icon::Settings, c.muted);
    text(
        p,
        r.left_center() + vec2(30., 0.),
        "Manage models",
        12.5,
        c.ink,
    );
    if locked {
        p.text(
            r.right_center() - vec2(10., 0.),
            Align2::RIGHT_CENTER,
            "Provider locked for this chat",
            FontId::proportional(11.5),
            c.muted,
        );
    } else {
        icon(p, r.right_center() - vec2(15., 0.), Icon::Right, c.muted);
    }
    hit.clicked()
}
fn effort_bar(ui: &mut Ui, model: &Model, c: Palette, reduced: bool) -> Option<Model> {
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 66.), Sense::hover());
    let p = ui.painter();
    p.hline(r.x_range(), r.top(), Stroke::new(1_f32, c.edge));
    let label = model.profile().map_or_else(
        || "Reasoning effort".into(),
        |profile| format!("Reasoning effort   ·   {}k context", profile.context / 1000),
    );
    text(p, r.min + vec2(10., 16.), &label, 11.5, c.faint);
    let bar = Rect::from_min_max(r.min + vec2(4., 31.), r.max - vec2(4., 2.));
    let levels = model.efforts();
    p.rect_filled(bar, 9., c.hover);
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
            p.rect_filled(rect, 6., c.raised);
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
    fn saved_routes_precede_examples_and_search_matches_visible_names_and_billing() {
        use crate::provider::Protocol;
        let mut prefs = Preferences::default();
        let direct = Protocol::OpenAI.direct("same-id").unwrap();
        prefs.gateways.push(direct.clone());
        let mut picker = ModelPicker::default();
        let list = picker.choices(&prefs.model, false, &prefs);
        let index = |p| list.iter().position(|c| c.model.provider == p).unwrap();
        assert_eq!(index(Provider::OpenAI), 0);
        assert!(list.iter().all(|v| v.model.provider != Provider::Claude));
        assert!(index(direct.provider) < index(Provider::ClaudeCode));
        assert!(index(direct.provider) < index(Provider::Ollama));
        for (query, expected) in [("same-id", direct.clone()), ("direct API", direct)] {
            picker.search = query.into();
            let matches = picker.choices(&prefs.model, false, &prefs);
            assert_eq!(matches.len(), 1);
            assert_eq!(matches[0].model, expected);
        }
    }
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
        for id in Provider::OpenAI.catalog() {
            selected = selected.with_id(id);
            assert!(selected.valid());
            assert!(selected.label().contains(char::is_numeric));
            prefs.remember(&selected);
        }
        assert_eq!(prefs.recent.len(), 7);
        let local = Model::new(Provider::Ollama);
        prefs.remember(&local);
        prefs.remember(&selected);
        assert_eq!(prefs.recent.len(), 8);
        assert_eq!(prefs.recent[1], local);
        prefs.favorites.push(prefs.recent[2].clone());
        let saved: Preferences =
            serde_json::from_str(&serde_json::to_string(&prefs).unwrap()).unwrap();
        let mut picker = ModelPicker::default();
        let collapsed = picker.choices(&selected, true, &saved);
        assert_eq!(collapsed.len(), 4);
        assert!(collapsed.iter().all(|v| !v.older));
        picker.expanded.push(Provider::OpenAI);
        let options = picker.choices(&selected, true, &saved);
        assert_eq!(options.len(), Provider::OpenAI.catalog().count());
        assert!(options[4].favorite && options[4].older);
        assert!(options[5].recent && options[5].older);
        assert_eq!(options[5].model.id, selected.id);
        assert!(
            options
                .iter()
                .any(|v| v.model.id == "gpt-6.3-astra" && v.model.effort == "high")
        );
    }
    #[test]
    fn retired_routes_never_surface_from_favorites_or_recents() {
        let model = Model::new(Provider::ChatGPT(42)).with_id("preview-only");
        let mut picker = ModelPicker::default();
        let mut prefs = Preferences::default();
        prefs.favorites.push(model.clone());
        prefs.remember(&model);
        assert!(picker.choices(&model, true, &prefs).is_empty());
        assert!(
            picker
                .choices(&model, false, &prefs)
                .iter()
                .all(|c| !c.model.provider.retired())
        );
        picker.search = "preview-only".into();
        assert!(picker.choices(&prefs.model, false, &prefs).is_empty());
        picker.search = "GPT-6.3 Astra".into();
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
        data["model"]["provider"] = "Claude".into();
        data["model"]["id"] = "sonnet".into();
        data["model"]["effort"] = "auto".into();
        let prefs: Preferences = serde_json::from_value(data).unwrap();
        let choices = ModelPicker::default().choices(&prefs.model, true, &prefs);
        assert_eq!(prefs.model.label(), "Claude Sonnet (latest)");
        assert!(choices.is_empty() && !prefs.enabled(&prefs.model));
    }
    /// Opens the picker on `selected`, sends one frame per key and returns the choice.
    fn press(picker: &mut ModelPicker, selected: &Model, keys: &[Key]) -> Option<Model> {
        let ctx = Context::default();
        let mut prefs = Preferences::default();
        let mut picked = None;
        let idle = [None; 3];
        for key in idle.into_iter().chain(keys.iter().copied().map(Some)) {
            let input = RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(420., 700.))),
                events: key
                    .map(|key| Event::Key {
                        key,
                        physical_key: None,
                        pressed: true,
                        repeat: false,
                        modifiers: Modifiers::NONE,
                    })
                    .into_iter()
                    .collect(),
                ..Default::default()
            };
            let _ = ctx.run(input, |ctx| {
                CentralPanel::default().show(ctx, |ui| {
                    picked = picker.controls(ui, selected, false, &mut prefs, 600., true);
                });
            });
        }
        picked
    }
    #[test]
    fn enter_keeps_a_current_model_that_is_hidden_until_an_arrow_moves() {
        let hidden = [
            Model::new(Provider::OpenAI).with_id("gpt-6.1-sol"),
            Model::new(Provider::ClaudeCode).with_id("claude-opus-5"),
        ];
        for mut selected in hidden {
            selected.effort = "max".into();
            assert!(selected.provider.older(&selected.id));
            let prefs = Preferences::default();
            let rows = ModelPicker::default().choices(&selected, false, &prefs);
            assert!(!rows.iter().any(|v| same(&v.model, &selected)));
            let open = |keys: &[Key]| press(&mut ModelPicker::default(), &selected, keys);
            assert_eq!(open(&[]), None);
            assert_eq!(open(&[Key::Enter]), Some(selected.clone()));
            let first = open(&[Key::ArrowDown, Key::Enter]).unwrap();
            assert!(same(&first, &rows[0].model));
            let last = open(&[Key::ArrowUp, Key::Enter]).unwrap();
            assert!(same(&last, &rows[rows.len() - 1].model));
        }
    }
    #[test]
    fn enter_keeps_the_current_model_after_its_highlight_is_collapsed_away() {
        let older = Model::new(Provider::OpenAI).with_id("gpt-6.1-sol");
        for id in ["gpt-6.1-terra", "gpt-6-astra"] {
            let selected = Model::new(Provider::OpenAI).with_id(id);
            let mut picker = ModelPicker {
                cursor: Some(older.clone()),
                ..Default::default()
            };
            assert_eq!(press(&mut picker, &selected, &[Key::Enter]), Some(selected));
        }
    }
    #[test]
    fn enter_never_keeps_a_model_that_cannot_be_used() {
        let retired = Model::new(Provider::ChatGPT(42)).with_id("preview-only");
        let picked = press(&mut ModelPicker::default(), &retired, &[Key::Enter]).unwrap();
        assert_eq!(picked.provider, Provider::OpenAI);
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
