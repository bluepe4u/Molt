//! Molt's pixel mascot, palette and small line icons.
use eframe::egui::*;
use std::sync::{Arc, LazyLock};

pub static APP_ICON: LazyLock<Arc<IconData>> = LazyLock::new(|| {
    Arc::new(
        eframe::icon_data::from_png_bytes(include_bytes!("../assets/icons/128.png"))
            .expect("embedded Molt icon must be a valid PNG"),
    )
});

pub struct Brand {
    pub light: TextureHandle,
    pub dark: TextureHandle,
}

pub fn brand(ctx: &Context) -> Brand {
    let dusk = eframe::icon_data::from_png_bytes(include_bytes!("../assets/pip-dusk.png"))
        .expect("embedded dark Molt icon must be a valid PNG");
    Brand {
        light: load_texture(ctx, "Molt sunrise", &APP_ICON),
        dark: load_texture(ctx, "Molt dusk", &dusk),
    }
}

pub fn pip_texture(ctx: &Context) -> TextureHandle {
    let sheet = eframe::icon_data::from_png_bytes(include_bytes!("../assets/pip-poses.png"))
        .expect("embedded Pip animation must be a valid PNG");
    load_texture(ctx, "Pip", &sheet)
}

fn load_texture(ctx: &Context, name: &str, icon: &IconData) -> TextureHandle {
    let size = [icon.width as usize, icon.height as usize];
    ctx.load_texture(
        name,
        ColorImage::from_rgba_unmultiplied(size, &icon.rgba),
        TextureOptions {
            magnification: TextureFilter::Nearest,
            mipmap_mode: Some(TextureFilter::Linear),
            ..TextureOptions::LINEAR
        },
    )
}

const fn rgb(n: u32) -> Color32 {
    Color32::from_rgb((n >> 16) as u8, (n >> 8) as u8, n as u8)
}
pub const CORAL: Color32 = rgb(0xff795e);
pub const WHITE: Color32 = rgb(0xfffaf5);
#[derive(Clone, Copy)]
pub struct Palette {
    pub bg: Color32,
    pub side: Color32,
    pub raised: Color32,
    pub ink: Color32,
    /// Resting controls and navigation sit between content and secondary copy.
    pub label: Color32,
    pub muted: Color32,
    pub edge: Color32,
    pub hover: Color32,
    pub accent: Color32,
    pub faint: Color32,
}
pub fn colors(light: bool) -> Palette {
    if light {
        Palette {
            bg: rgb(0xfdfcf9),
            side: rgb(0xf5f4f1),
            raised: Color32::WHITE,
            ink: rgb(0x343331),
            label: rgb(0x4b4a47),
            muted: rgb(0x5c5b58),
            edge: rgb(0xe4e2dc),
            hover: rgb(0xedece7),
            accent: rgb(0xa63e26),
            faint: rgb(0x696965),
        }
    } else {
        Palette {
            bg: rgb(0x0f0f11),
            side: rgb(0x141417),
            raised: rgb(0x18181c),
            ink: rgb(0xdedee3),
            label: rgb(0xc0c0c8),
            muted: rgb(0xa3a3ad),
            edge: rgb(0x29292d),
            hover: rgb(0x232328),
            accent: rgb(0xf29783),
            faint: rgb(0x898992),
        }
    }
}
/// Desktop type scale in logical points. Conversation text follows the user's size.
pub mod type_scale {
    pub const CAPTION: f32 = 12.;
    pub const BODY: f32 = 13.;
    pub const LABEL: f32 = 14.;
    pub const METRIC: f32 = 18.;
    pub const TITLE: f32 = 23.;
}

pub mod gap {
    pub const XS: f32 = 4.;
    pub const SM: f32 = 8.;
    pub const MD: f32 = 12.;
    pub const LG: f32 = 16.;
    pub const XL: f32 = 24.;
    pub const CONTROL: f32 = 30.;
}

pub fn style(ctx: &Context, light: bool) {
    // egui stores separate styles per theme. Select Molt's preference before
    // styling so a later OS theme event cannot restore the blinking caret.
    ctx.set_theme(if light { Theme::Light } else { Theme::Dark });
    let c = colors(light);
    let mut v = if light {
        Visuals::light()
    } else {
        Visuals::dark()
    };
    // egui's default dark-mode coverage boost thickens even regular DM Sans.
    if !light {
        v.text_alpha_from_coverage = epaint::AlphaFromCoverage::Gamma(0.85);
    }
    v.text_cursor.blink = false;
    v.text_cursor.stroke.color = c.ink;
    v.weak_text_color = Some(c.muted);
    v.text_edit_bg_color = Some(c.bg);
    for widget in [
        &mut v.widgets.noninteractive,
        &mut v.widgets.inactive,
        &mut v.widgets.hovered,
        &mut v.widgets.active,
        &mut v.widgets.open,
    ] {
        widget.fg_stroke = Stroke::new(1_f32, c.ink);
        widget.expansion = 0.;
        widget.corner_radius = CornerRadius::same(6);
        widget.bg_stroke = Stroke::NONE;
    }
    v.widgets.inactive.fg_stroke.color = c.label;
    v.widgets.inactive.bg_stroke = Stroke::new(1_f32, c.edge);
    v.widgets.active.weak_bg_fill = c.hover.lerp_to_gamma(c.ink, 0.10);
    v.widgets.active.bg_stroke = Stroke::new(1.5_f32, c.accent);
    v.widgets.open.weak_bg_fill = c.hover;
    v.popup_shadow = epaint::Shadow {
        offset: [0, 8],
        blur: 26,
        spread: 1,
        color: Color32::from_black_alpha(if light { 33 } else { 112 }),
    };
    v.hyperlink_color = if light { rgb(0x00668c) } else { rgb(0x55cbe3) };

    v.error_fg_color = c.accent;
    v.warn_fg_color = if light { rgb(0x88490b) } else { rgb(0xffc181) };
    v.code_bg_color = c.hover;
    v.widgets.noninteractive.bg_fill = c.side;
    v.widgets.inactive.bg_fill = c.hover;
    v.widgets.hovered.bg_fill = c.edge;
    v.widgets.active.bg_fill = v.widgets.active.weak_bg_fill;
    v.widgets.open.bg_fill = c.hover;
    v.panel_fill = c.bg;
    v.window_fill = c.raised;
    v.extreme_bg_color = c.bg;
    v.window_stroke = Stroke::new(1_f32, c.edge);
    v.selection.bg_fill = c.faint.gamma_multiply(0.29);
    v.selection.stroke = Stroke::new(1.5_f32, c.accent);
    v.widgets.noninteractive.bg_stroke = Stroke::new(1_f32, c.edge);
    v.widgets.inactive.weak_bg_fill = c.side.lerp_to_gamma(c.hover, 0.45);
    v.widgets.hovered.weak_bg_fill = c.hover;
    v.widgets.hovered.bg_stroke = Stroke::new(1_f32, c.edge.lerp_to_gamma(c.faint, 0.45));
    v.window_corner_radius = CornerRadius::same(14);
    ctx.set_visuals(v);
    ctx.style_mut(|s| {
        s.text_styles
            .insert(TextStyle::Body, FontId::proportional(type_scale::BODY));
        s.text_styles
            .insert(TextStyle::Button, FontId::proportional(type_scale::BODY));
        s.spacing.button_padding = vec2(9., 4.);
        s.spacing.interact_size.y = 26.;
        s.interaction.tooltip_delay = 0.4;
        s.spacing.tooltip_width = 360.;
        s.spacing.text_edit_width = 165.;
        s.visuals.interact_cursor = Some(CursorIcon::PointingHand);
        s.spacing.item_spacing = vec2(6., 5.);
    });
}
// DM Sans 4.004, optical size 14. Only Markdown emphasis uses the medium face.
pub fn fonts(ctx: &Context) {
    let mut f = FontDefinitions::default();
    let family = FontFamily::Proportional;
    for (name, bytes) in [
        ("DM", include_bytes!("../assets/DM-Regular.ttf").as_slice()),
        (
            "DM Medium",
            include_bytes!("../assets/DM-Medium.ttf").as_slice(),
        ),
    ] {
        f.font_data
            .insert(name.into(), FontData::from_static(bytes).into());
    }
    // egui doesn't consult system fonts. Keep existing UI and literal code
    // faces first; these portable outlines cover Japanese and newer emoji.
    for (name, bytes) in [
        (
            "Zen Japanese",
            include_bytes!("../assets/Zen-Japanese.ttf").as_slice(),
        ),
        (
            "Noto Emoji fallback",
            include_bytes!("../assets/Noto-Emoji.ttf").as_slice(),
        ),
    ] {
        f.font_data
            .insert(name.into(), FontData::from_static(bytes).into());
        for family in [FontFamily::Proportional, FontFamily::Monospace] {
            f.families.get_mut(&family).unwrap().push(name.into());
        }
    }
    // Hack already leads monospace. Use it for box drawing in prose and
    // emphasis only after the existing faces have had their pick.
    f.families.get_mut(&family).unwrap().push("Hack".into());

    // Noto's deeper descent puts the marks above the DM Sans and Hack
    // baselines when egui centers the fallback face.
    let symbols =
        FontData::from_static(include_bytes!("../assets/Noto-Symbols.ttf")).tweak(FontTweak {
            y_offset_factor: 0.12,
            ..Default::default()
        });
    f.font_data.insert("Noto Symbols".into(), symbols.into());
    for family in [FontFamily::Proportional, FontFamily::Monospace] {
        f.families
            .get_mut(&family)
            .unwrap()
            .push("Noto Symbols".into());
    }
    let mut medium = f.families[&family].clone();
    medium.insert(0, "DM Medium".into());
    f.families.insert(FontFamily::Name("medium".into()), medium);
    f.families.get_mut(&family).unwrap().insert(0, "DM".into());
    for (name, bytes) in [
        (
            "wordmark",
            include_bytes!("../assets/wordmark.ttf").as_slice(),
        ),
        (
            "tagline",
            include_bytes!("../assets/tagline.ttf").as_slice(),
        ),
    ] {
        f.font_data
            .insert(name.into(), FontData::from_static(bytes).into());
        f.families
            .insert(FontFamily::Name(name.into()), vec![name.into()]);
    }
    ctx.set_fonts(f);
}
pub fn medium(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("medium".into()))
}

// Rows: rest/wave/blink, two for the lid, arm lift, and the scallop.
// All animation uses the same cached texture, including the separating halves.
fn frame_uv(frame: usize) -> Rect {
    let cell = vec2(0.25, 0.2);
    let origin = pos2((frame % 4) as f32 * cell.x, (frame / 4) as f32 * cell.y);
    Rect::from_min_size(origin, cell)
}

fn pip_frame(p: &Painter, texture: TextureId, at: Pos2, width: f32, frame: usize) {
    let rect = Rect::from_center_size(at, vec2(width, width * 0.75));
    p.image(texture, rect, frame_uv(frame), Color32::WHITE);
}

// Keep the claw up between swings; only cross the keyboard on the way in/out.
fn wave_frame(t: f32) -> usize {
    match t {
        ..0.04 | 0.96.. => 0,
        ..0.08 | 0.92.. => 12,
        ..0.12 | 0.88.. => 13,
        ..0.16 | 0.84.. => 14,
        ..0.32 | 0.59..0.72 => 1,
        0.49..0.59 => 3,
        _ => 2,
    }
}

pub fn pip(p: &Painter, texture: TextureId, at: Pos2, width: f32, t: f32) {
    pip_frame(p, texture, at, width, wave_frame(t));
}

pub fn review_pip(p: &Painter, texture: TextureId, at: Pos2) {
    pip_frame(p, texture, at, 34., 15);
}

// The arm stays down during the jump and while the laptop is opening.
fn startup_frame(t: f32) -> usize {
    match t {
        ..0.72 => 4,
        ..1.16 => 4 + (((t - 0.72) / 0.055) as usize).min(7),
        ..1.20 => 12,
        ..1.24 => 13,
        ..1.28 => 14,
        ..1.35 => 3,
        ..1.43 => 1,
        ..1.50 => 2,
        ..1.54 => 14,
        ..1.58 => 13,
        ..1.62 => 12,
        _ => 0,
    }
}

fn glint(p: &Painter, at: Pos2, k: f32, col: Color32) {
    for i in 0..4 {
        let a = Vec2::angled(i as f32 * std::f32::consts::FRAC_PI_2);
        let b = a.rot90();
        p.add(Shape::convex_polygon(
            vec![at + a * k, at + b * k * 0.22, at - b * k * 0.22],
            col,
            Stroke::NONE,
        ));
    }
}
pub fn wordmark(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("wordmark".into()))
}
pub fn tagline(p: &Painter, center: Pos2, size: f32) {
    let phrase = "Give your ideas a new shell!";
    let font = FontId::new(size, FontFamily::Name("tagline".into()));
    let mut job = text::LayoutJob::default();
    let stops = [
        rgb(0xff9127),
        rgb(0xff5153),
        rgb(0xfb429c),
        rgb(0xa55bf4),
        rgb(0x4086ff),
    ];
    for (i, ch) in phrase.char_indices() {
        let t = i as f32 * 4. / phrase.len() as f32;
        let n = t as usize;
        let color = Color32::from(
            Rgba::from(stops[n]) * (1. - t.fract()) + Rgba::from(stops[n + 1]) * t.fract(),
        );
        job.append(&ch.to_string(), 0., TextFormat::simple(font.clone(), color));
    }
    let g = p.layout_job(job);
    p.galley(center - g.size() * 0.5, g, WHITE);
}
pub fn welcome(ui: &mut Ui, texture: TextureId, center: Pos2, t: f32, c: Palette) -> Response {
    let at = center - vec2(74., 0.);
    let pi = std::f32::consts::PI;
    let response = ui
        .interact(
            Rect::from_center_size(at, vec2(96., 72.)),
            ui.id().with("Pip"),
            Sense::click(),
        )
        .on_hover_cursor(CursorIcon::PointingHand);
    let p = ui.painter();
    let bounce = (pi * t).sin().max(0.);
    p.add(Shape::ellipse_filled(
        at + vec2(-2., 31.),
        vec2(35. - bounce * 6., 2.5),
        c.accent.gamma_multiply(0.13),
    ));
    for (x, y, size, color) in [
        (-49., -14., 4., rgb(0xffae64)),
        (14., -31., 4.5, rgb(0xff856a)),
        (-33., -23., 2., rgb(0xd295e0)),
        (44., 15., 2., rgb(0xffae64)),
    ] {
        glint(
            p,
            at + vec2(x, y - bounce * 5.),
            size * (1. + bounce * 0.4),
            color,
        );
    }
    pip(p, texture, at - vec2(0., 5. * bounce), 96., t);
    p.text(
        center - vec2(22., 3.),
        Align2::LEFT_CENTER,
        "Molt",
        wordmark(66.),
        c.ink,
    );
    response
}
fn smoothstep(a: f32, b: f32, t: f32) -> f32 {
    let x = ((t - a) / (b - a)).clamp(0., 1.);
    x * x * (3. - 2. * x)
}

fn scallop(p: &Painter, texture: TextureId, center: Pos2, t: f32) {
    if t >= 0.69 {
        return;
    }
    let rect = Rect::from_center_size(center, vec2(192., 144.));
    if t < 0.22 {
        // Rock once, then catch the light along the first hairline fracture.
        let tilt = (t / 0.22 * std::f32::consts::TAU).sin() * 0.105;
        let frame = if t < 0.13 { 16 } else { 17 };
        let mut mesh = Mesh::with_texture(texture);
        mesh.add_rect_with_uv(rect, frame_uv(frame), Color32::WHITE);
        mesh.rotate(emath::Rot2::from_angle(tilt), center + vec2(0., 28.));
        p.add(mesh);
        return;
    }
    // Hold the bright seam for a beat. Each half spins about its own center
    // as it travels outward and falls, leaving room for Pip to spring through.
    let u = ((t - 0.26) / 0.43).max(0.);
    let spread = 1. - (1. - u).powi(2);
    let tint = Color32::WHITE.gamma_multiply(1. - smoothstep(0.43, 0.69, t));
    for (frame, side) in [(18, -1.), (19, 1.)] {
        let delta = vec2(side * spread * 74., u * (99. * u - 36.));
        let pivot = center + delta + vec2(side * 20., 0.);
        let mut half = Mesh::with_texture(texture);
        half.add_rect_with_uv(rect.translate(delta), frame_uv(frame), tint);
        half.rotate(emath::Rot2::from_angle(side * u * 1.3), pivot);
        p.add(half);
    }
}

pub const LANDING: Pos2 = pos2(32., 51.);
pub fn intro(ui: &mut Ui, texture: TextureId, t: f32, light: bool) {
    let p = ui.painter();
    let c = colors(light);
    let ease = |a, b| smoothstep(a, b, t);
    let jump = ease(0.25, 0.72);
    let word = ease(0.62, 1.15);
    let fly = ease(1.4, 1.9);
    let pi = std::f32::consts::PI;
    let center = ui.max_rect().center();
    let h = (jump * pi).sin();
    let at =
        (center - vec2(77. * jump, h * 44.)).lerp(LANDING, fly) - vec2(0., (fly * pi).sin() * 38.);
    let k = 1.36 - fly * 1.01;
    scallop(p, texture, center, t);
    for s in [-1., 1.] {
        for n in 0..5 {
            let dir = Vec2::angled(pi * (n as f32 / 5. - 0.4));
            glint(
                p,
                center + vec2(s * dir.x, dir.y) * (38. + jump * 54.),
                (3. + n as f32 % 3.) * h,
                if n % 2 == 0 { CORAL } else { rgb(0xffbd75) },
            );
        }
    }
    let appear = ease(0.26, 0.47);
    if appear > 0. {
        pip_frame(p, texture, at, 96. * k * appear, startup_frame(t));
    }
    if word > 0. {
        let left = at.x + 54. * k;
        let clip = Rect::from_min_max(
            pos2(left, 0.),
            pos2(left + 130. * k * word, ui.max_rect().bottom()),
        );
        p.with_clip_rect(clip).text(
            pos2(left, at.y),
            Align2::LEFT_CENTER,
            "Molt",
            wordmark(52. * k),
            c.ink,
        );
    }
    ui.ctx().request_repaint();
}
#[derive(Clone, Copy)]
pub enum Icon {
    Plus,
    Folder,
    Chat,
    Shield,

    Arrow,
    Stop,
    Branch,
    Search,
    Activity,
    Settings,
    More,
    Down,
    Panel,
    Work,
    Close,
    Refresh,
    Check,
    Right,
    SidebarRight,
    Terminal,
    Code,
    File,
    Globe,
    Copy,
    Clock,
    Pin,
    Trash,
    Pencil,
    Star(bool),
}
pub fn icon(p: &Painter, c: Pos2, glyph: Icon, color: Color32) {
    let stroke = Stroke::new(1_f32, color);
    let q = |x, y| c + vec2(x, y) * 0.89;
    let path = |points: &[(f32, f32)]| {
        p.add(Shape::line(
            points.iter().map(|&(x, y)| q(x, y)).collect(),
            stroke,
        ));
    };
    let ring = |point, r| {
        p.circle_stroke(point, r, stroke);
    };
    match glyph {
        Icon::Close => {
            path(&[(-5., -5.), (5., 5.)]);
            path(&[(-5., 5.), (5., -5.)]);
        }
        Icon::File | Icon::Work => {
            p.rect_stroke(
                Rect::from_center_size(c, vec2(11., 13.)),
                1.6,
                stroke,
                StrokeKind::Inside,
            );
            if matches!(glyph, Icon::Work) {
                for (y, x) in [(-3., 3.), (0., 3.), (3., 0.5)] {
                    path(&[(-3., y), (x, y)]);
                }
            }
        }
        Icon::Copy => {
            p.rect_stroke(
                Rect::from_center_size(q(2., 2.), vec2(9., 10.)),
                2.,
                stroke,
                StrokeKind::Middle,
            );
            path(&[(-5., 3.), (-7., 3.), (-7., -7.), (2., -7.), (2., -5.)]);
        }
        Icon::Refresh => {
            p.add(Shape::line(
                (0..=24)
                    .map(|n| c + Vec2::angled(0.28 + n as f32 * 0.219) * 5.5)
                    .collect(),
                stroke,
            ));
            path(&[(5., -7.), (5., -3.), (1., -3.)]);
        }
        Icon::Check => path(&[(-5., 0.), (-2., 3.), (6., -5.)]),
        Icon::Right => path(&[(-2., -4.), (2., 0.), (-2., 4.)]),
        Icon::Clock => {
            ring(c, 6.);
            path(&[(0., -4.), (0., 0.), (3., 1.5)]);
        }
        Icon::Pin => {
            path(&[(-6., 6.), (-2., 2.)]);
            path(&[
                (-5., -1.),
                (0., -3.),
                (2., -7.),
                (7., -2.),
                (3., 0.),
                (1., 5.),
                (-5., -1.),
            ]);
        }
        Icon::Trash => {
            path(&[(-7., -4.), (7., -4.)]);
            path(&[(-2., -6.), (2., -6.)]);
            path(&[(-5., -4.), (-4., 6.), (4., 6.), (5., -4.)]);
        }
        Icon::Globe => {
            ring(c, 6.);
            path(&[(-6., 0.), (6., 0.)]);
            p.add(Shape::ellipse_stroke(c, vec2(2.7, 6.), stroke));
        }
        Icon::Terminal => {
            path(&[(-6., -5.), (-1., 0.), (-6., 5.)]);
            path(&[(1., 5.), (7., 5.)]);
        }
        Icon::Code => {
            path(&[(-3., -4.), (-7., 0.), (-3., 4.)]);
            path(&[(3., -4.), (7., 0.), (3., 4.)]);
        }
        Icon::Pencil => {
            path(&[(0., -5.), (-6., -5.), (-6., 6.), (5., 6.), (5., 0.)]);
            path(&[
                (-2., 2.),
                (-1., -1.),
                (5., -7.),
                (7., -5.),
                (1., 1.),
                (-2., 2.),
            ]);
        }
        Icon::Star(filled) => {
            let points: Vec<_> = (0..=10)
                .map(|i| {
                    c + Vec2::angled((i as f32 * 0.2 - 0.5) * std::f32::consts::PI)
                        * if i % 2 == 0 { 5.1 } else { 2.6 }
                })
                .collect();
            if filled {
                for pair in points.windows(2) {
                    p.add(Shape::convex_polygon(
                        vec![c, pair[0], pair[1]],
                        color,
                        Stroke::NONE,
                    ));
                }
            }
            p.add(Shape::line(points, stroke));
        }
        Icon::Plus => {
            path(&[(-6., 0.), (6., 0.)]);
            path(&[(0., -6.), (0., 6.)]);
        }
        Icon::Folder => {
            path(&[
                (-7., 5.),
                (-7., -5.),
                (-2., -5.),
                (0., -3.),
                (7., -3.),
                (7., 5.),
                (-7., 5.),
            ]);
        }
        Icon::Chat => {
            path(&[
                (-5., -5.),
                (5., -5.),
                (7., -3.),
                (7., 3.),
                (5., 5.),
                (-2., 5.),
                (-6., 7.),
                (-6., -4.),
                (-5., -5.),
            ]);
        }
        Icon::Shield => {
            path(&[
                (0., -7.),
                (6., -5.),
                (5., 2.),
                (3., 5.),
                (0., 7.),
                (-3., 5.),
                (-5., 2.),
                (-6., -5.),
                (0., -7.),
            ]);
            path(&[(-2.5, 0.), (-0.5, 2.), (3., -2.)]);
        }
        Icon::Arrow => {
            path(&[(0., 7.), (0., -6.)]);
            path(&[(-6., 0.), (0., -6.), (6., 0.)]);
        }
        Icon::Stop => {
            p.rect_filled(Rect::from_center_size(c, Vec2::splat(9.)), 1.5, color);
        }
        Icon::Branch => {
            ring(q(-3.5, 5.), 1.65);
            ring(q(4., -5.), 1.65);
            path(&[(-3.5, -6.), (-3.5, 3.)]);
            path(&[(-3.5, 3.), (-1., 1.), (2., 0.), (3.5, -3.)]);
        }
        Icon::Search => {
            ring(q(-1., -1.), 5.);
            path(&[(3., 3.), (7., 7.)]);
        }
        Icon::Activity => path(&[
            (-7., 0.),
            (-4., 0.),
            (-1., -6.),
            (2., 6.),
            (4., 0.),
            (7., 0.),
        ]),
        Icon::Settings => {
            ring(c, 5.5);
            ring(c, 2.);
            for n in 0..8 {
                let d = Vec2::angled(std::f32::consts::FRAC_PI_4 * n as f32);
                p.line_segment([c + d * 5.5, c + d * 7.5], stroke);
            }
        }
        Icon::More => {
            for n in [-5., 0., 5.] {
                p.circle_filled(q(0., n), 0.9, color);
            }
        }
        Icon::Down => path(&[(-4., -2.), (0., 2.), (4., -2.)]),
        Icon::Panel | Icon::SidebarRight => {
            p.rect_stroke(
                Rect::from_center_size(c, vec2(14., 12.)),
                2.,
                stroke,
                StrokeKind::Middle,
            );
            let x = if matches!(glyph, Icon::Panel) {
                -2.5
            } else {
                2.5
            };
            path(&[(x, -6.), (x, 6.)]);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Context, FontId, fonts, medium, startup_frame};

    #[test]
    fn answer_and_review_fonts_cover_status_marks_and_box_lines() {
        let ctx = Context::default();
        fonts(&ctx);
        let _ = ctx.run(Default::default(), |ctx| {
            ctx.fonts_mut(|f| {
                for font in [
                    FontId::proportional(14.),
                    medium(14.),
                    FontId::monospace(13.),
                ] {
                    for ch in "✓✗✘✕☒●◆⇒├│└─".chars() {
                        assert!(f.has_glyph(&font, ch), "{font:?} missing {ch}");
                    }
                }
            });
        });
    }

    #[test]
    fn review_font_does_not_add_invisible_characters() {
        let ctx = Context::default();
        fonts(&ctx);
        let _ = ctx.run(Default::default(), |ctx| {
            ctx.fonts_mut(|f| {
                let mono = FontId::monospace(13.);
                for ch in '\u{fe00}'..='\u{fe0f}' {
                    assert!(!f.has_glyph(&mono, ch), "unexpected glyph for {ch:?}");
                }
                // egui synthesizes zero-width glyphs for these controls even
                // without a font mapping, so check the actual font tables too.
                let mut font = f.fonts.font(&mono.family);
                for ch in ['\u{200b}', '\u{200d}', '\u{202e}', '\u{2060}'] {
                    assert!(!font.characters().contains_key(&ch), "font maps {ch:?}");
                }
            });
        });
    }

    #[test]
    fn pip_lands_opens_the_laptop_then_waves_and_settles() {
        let mut frames: Vec<_> = (0..=190)
            .map(|tick| startup_frame(tick as f32 / 100.))
            .collect();
        frames.dedup();
        assert_eq!(
            frames,
            [4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 3, 1, 2, 14, 13, 12, 0]
        );
        assert_eq!(startup_frame(0.72), 4);
        assert_eq!(startup_frame(1.65), 0);
    }
}
