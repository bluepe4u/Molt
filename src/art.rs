//! Molt's vector mascot, palette and small line icons.
use eframe::egui::*;
use std::sync::{Arc, LazyLock};

pub static APP_ICON: LazyLock<Arc<IconData>> = LazyLock::new(|| {
    Arc::new(
        eframe::icon_data::from_png_bytes(include_bytes!("../assets/icons/128.png"))
            .expect("embedded Molt icon must be a valid PNG"),
    )
});

pub fn icon_texture(ctx: &Context) -> TextureHandle {
    let icon = &*APP_ICON;
    let size = [icon.width as usize, icon.height as usize];
    ctx.load_texture(
        "Molt",
        ColorImage::from_rgba_unmultiplied(size, &icon.rgba),
        TextureOptions::LINEAR.with_mipmap_mode(Some(TextureFilter::Linear)),
    )
}

const fn rgb(n: u32) -> Color32 {
    Color32::from_rgb((n >> 16) as u8, (n >> 8) as u8, n as u8)
}
pub const CORAL: Color32 = rgb(0xff795e);
pub const WHITE: Color32 = rgb(0xfffaf5);
pub const COAL: Color32 = rgb(0x241517);
#[derive(Clone, Copy)]
pub struct Palette {
    pub bg: Color32,
    pub side: Color32,
    pub raised: Color32,
    pub ink: Color32,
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
            ink: rgb(0x262524),
            muted: rgb(0x62625e),
            edge: rgb(0xe4e2dc),
            hover: rgb(0xeae8e3),
            accent: rgb(0xb33f25),
            faint: rgb(0x686864),
        }
    } else {
        Palette {
            bg: rgb(0x0f0f11),
            side: rgb(0x141417),
            raised: rgb(0x18181c),
            ink: rgb(0xf0eff2),
            muted: rgb(0xaaaab0),
            edge: rgb(0x29292d),
            hover: rgb(0x27272c),
            accent: rgb(0xff917a),
            faint: rgb(0x8f8f99),
        }
    }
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
    v.text_cursor.blink = false;
    v.weak_text_color = Some(c.muted);
    v.text_edit_bg_color = Some(c.bg);
    for widget in [
        &mut v.widgets.noninteractive,
        &mut v.widgets.inactive,
        &mut v.widgets.hovered,
        &mut v.widgets.active,
        &mut v.widgets.open,
    ] {
        widget.fg_stroke.color = c.ink;
        widget.expansion = 0.;
        widget.corner_radius = CornerRadius::same(8);
        widget.bg_stroke = Stroke::NONE;
    }
    v.widgets.inactive.bg_stroke = Stroke::new(1_f32, c.edge);
    v.widgets.active.weak_bg_fill = c.hover;
    v.widgets.active.bg_stroke = Stroke::new(1_f32, c.faint);
    v.widgets.open.weak_bg_fill = c.hover;
    v.popup_shadow = epaint::Shadow {
        offset: [0, 8],
        blur: 26,
        spread: 1,
        color: Color32::from_black_alpha(if light { 33 } else { 112 }),
    };
    v.hyperlink_color = if light { rgb(0x00668c) } else { rgb(0x55cbe3) };

    v.panel_fill = c.bg;
    v.window_fill = c.raised;
    v.extreme_bg_color = c.bg;
    v.window_stroke = Stroke::new(1_f32, c.edge);
    v.selection.bg_fill = c.faint.gamma_multiply(0.29);
    v.selection.stroke = Stroke::new(1_f32, c.muted);
    v.widgets.noninteractive.bg_stroke = Stroke::new(1_f32, c.edge);
    v.widgets.inactive.weak_bg_fill = c.hover;
    v.widgets.hovered.weak_bg_fill = c.edge;
    v.widgets.hovered.bg_stroke = Stroke::new(1_f32, c.faint);
    v.window_corner_radius = CornerRadius::same(14);
    ctx.set_visuals(v);
    ctx.style_mut(|s| {
        s.text_styles
            .insert(TextStyle::Body, FontId::proportional(13.));
        s.text_styles
            .insert(TextStyle::Button, FontId::proportional(13.));
        s.spacing.button_padding = vec2(10., 6.);
        s.spacing.interact_size.y = 26.;
        s.interaction.tooltip_delay = 0.5;
        s.spacing.text_edit_width = 165.;
        s.visuals.interact_cursor = Some(CursorIcon::PointingHand);
        s.spacing.item_spacing = vec2(6., 5.);
    });
}
pub fn fonts(ctx: &Context) {
    let mut f = FontDefinitions::default();
    let family = FontFamily::Proportional;
    for (name, bytes) in [
        ("DM", include_bytes!("../assets/DM-Regular.ttf").as_slice()),
        (
            "DM Bold",
            include_bytes!("../assets/DM-Bold.ttf").as_slice(),
        ),
    ] {
        f.font_data
            .insert(name.into(), FontData::from_static(bytes).into());
    }
    let mut bold = f.families[&family].clone();
    bold.insert(0, "DM Bold".into());
    f.families.insert(FontFamily::Name("bold".into()), bold);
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
pub fn bold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("bold".into()))
}

// The split claws, segmented legs and eye highlights stay legible even at 30px.
pub fn pip(p: &Painter, at: Pos2, k: f32, wave: f32, blink: f32, gaze: Vec2) {
    let pt = |x, y| at + vec2(x, y) * k;
    let dark = rgb(0xcb443d);
    let red = rgb(0xf65d48);
    let hot = rgb(0xff8061);
    let gold = rgb(0xffbb89);
    let stroke = |points: Vec<Pos2>, w, color| {
        p.add(Shape::line(points, Stroke::new(k * w, color)));
    };
    let ellipse = |x, y, rx, ry, col| {
        p.add(Shape::ellipse_filled(pt(x, y), vec2(rx, ry) * k, col));
    };
    for s in [-1., 1.] {
        let q = |x: f32, y: f32| pt(s * x, y);
        for i in 0..3 {
            let n = i as f32;
            let toe = q(33. - 6. * n, 12. + n * 3.5);
            stroke(
                vec![q(14., 4.), q(28. - n * 5., 5. + n * 4.), toe],
                3.6,
                if i == 0 { red } else { dark },
            );
            p.circle_filled(toe, 1.8 * k, red);
        }
        let lift = if s > 0. { wave * 9. } else { -wave * 1.5 };
        let c = |x: f32, y: f32| q(33. + x, -9. + y - lift);
        stroke(
            vec![q(18., 1.), q(29., 0. - lift * 0.3), c(0., 2.)],
            4.,
            dark,
        );
        p.circle_filled(c(0., 0.), 8.8 * k, red);
        p.add(Shape::convex_polygon(
            vec![
                c(0., -4.),
                c(1., -12.),
                c(5., -15.),
                c(9., -11.),
                c(10., -5.),
                c(7., 3.),
            ],
            hot,
            Stroke::NONE,
        ));
        p.add(Shape::convex_polygon(
            vec![
                c(-8., 0.),
                c(-10., -7.),
                c(-8., -12.),
                c(-5., -11.),
                c(-2., -4.),
                c(-1., 0.),
            ],
            CORAL,
            Stroke::NONE,
        ));
        stroke(vec![c(4., -11.), c(6., -9.), c(6.5, -7.)], 1.8, gold);
    }
    ellipse(0., 4., 24., 14., dark);
    ellipse(0., 1.5, 24., 14.5, red);
    ellipse(0., -1., 22.5, 13., hot);
    ellipse(0., 7., 11., 4., rgb(0xff9671));
    for s in [-1., 1.] {
        let x = s * 10.;
        ellipse(x, -10., 7.7, 8., hot);
        let open = (1. - blink).max(0.04);
        ellipse(x, -10., 5.85, 6.35 * open, WHITE);
        ellipse(
            x - s * 0.5 + gaze.x,
            -10. + gaze.y * open,
            3.35,
            4.3 * open,
            COAL,
        );
        ellipse(x - 1. + gaze.x, -11.7 + gaze.y, 1.15, 1.25 * open, WHITE);
        ellipse(s * 15., 1., 3.2, 1.7, rgb(0xffb083));
        ellipse(s * 19., -3., 0.9, 0.9, gold);
    }
    stroke(
        vec![
            pt(-4., 0.),
            pt(-2., 2.2),
            pt(0., 2.7),
            pt(2., 2.2),
            pt(4., 0.),
        ],
        1.7,
        COAL,
    );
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
pub fn welcome(ui: &mut Ui, center: Pos2, t: f32, c: Palette) -> Response {
    let at = center - vec2(74., 0.);
    let pi = std::f32::consts::PI;
    let response = ui
        .interact(
            Rect::from_center_size(at, vec2(92., 64.)),
            ui.id().with("Pip"),
            Sense::click(),
        )
        .on_hover_cursor(CursorIcon::PointingHand);
    let p = ui.painter();
    let bounce = (pi * t).sin().max(0.);
    let gaze = if t < 1. {
        vec2((t * 6.).sin(), 0.)
    } else {
        Vec2::ZERO
    };
    p.add(Shape::ellipse_filled(
        at + vec2(0., 22.),
        vec2(27. - bounce * 6., 2.5),
        c.accent.gamma_multiply(0.13),
    ));
    for (x, y, size, color) in [
        (-49., -14., 4., rgb(0xffae64)),
        (28., -31., 4.5, rgb(0xff856a)),
        (-36., -26., 2., rgb(0xd295e0)),
        (44., 9., 2., rgb(0xffae64)),
    ] {
        glint(
            p,
            at + vec2(x, y - bounce * 5.),
            size * (1. + bounce * 0.4),
            color,
        );
    }
    pip(
        p,
        at - vec2(0., 5. * bounce),
        0.94,
        0.28 + (t * 4. * pi).sin() * bounce,
        (1. - (t - 0.54).abs() * 14.).max(0.),
        gaze,
    );
    p.text(
        center - vec2(22., 3.),
        Align2::LEFT_CENTER,
        "Molt",
        wordmark(66.),
        c.ink,
    );
    response
}
pub const LANDING: Pos2 = pos2(32., 51.);
pub fn intro(ui: &mut Ui, t: f32, light: bool) {
    let p = ui.painter();
    let c = colors(light);
    let ease = |a: f32, b: f32| {
        let x = ((t - a) / (b - a)).clamp(0., 1.);
        x * x * (3. - 2. * x)
    };
    let jump = ease(0.22, 0.87);
    let word = ease(0.55, 1.15);
    let fly = ease(1.32, 1.9);
    let pi = std::f32::consts::PI;
    let center = ui.max_rect().center();
    let h = (jump * pi).sin();
    let at =
        (center - vec2(77. * jump, h * 44.)).lerp(LANDING, fly) - vec2(0., (fly * pi).sin() * 38.);
    let k = 1.36 - fly * 1.01;
    for s in [-1., 1.] {
        let split = ease(0.15, 0.78);
        let q = |x: f32, y: f32| center + vec2(s * (x + split * 52.), y + split * 28.);
        let tint = c.accent.gamma_multiply(1. - split);
        p.add(Shape::convex_polygon(
            vec![
                q(1., -24.),
                q(20., -21.),
                q(34., -7.),
                q(35., 12.),
                q(22., 21.),
                q(1., 20.),
            ],
            tint,
            Stroke::NONE,
        ));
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
    let appear = ease(0.08, 0.38);
    pip(
        p,
        at,
        k * appear,
        ((t - 0.2) * 10.).sin() * 0.65,
        (1. - (t - 1.1).abs() * 20.).max(0.),
        Vec2::ZERO,
    );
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
    Archive,
    Pin,
    Trash,
    Pencil,
    Star(bool),
}
pub fn icon(p: &Painter, c: Pos2, glyph: Icon, color: Color32) {
    let stroke = Stroke::new(1.35_f32, color);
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
        Icon::Archive => {
            p.rect_stroke(
                Rect::from_center_size(c, vec2(13., 11.)),
                2.,
                stroke,
                StrokeKind::Inside,
            );
            path(&[(-6., -2.), (6., -2.)]);
            path(&[(-2., 1.), (2., 1.)]);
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
            p.add(Shape::line(points, Stroke::new(1.1_f32, color)));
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
            p.rect_filled(Rect::from_center_size(c, Vec2::splat(11.)), 2., color);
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
                p.circle_filled(q(0., n), 1.1, color);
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
