//! Molt's vector mascot, palette and small line icons.
use eframe::egui::*;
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
            muted: rgb(0x696966),
            edge: rgb(0xe4e2dc),
            hover: rgb(0xeae8e3),
            accent: rgb(0xbf482d),
            faint: rgb(0x7d7c79),
        }
    } else {
        Palette {
            bg: rgb(0x101114),
            side: rgb(0x16171b),
            raised: rgb(0x1c1d22),
            ink: rgb(0xf0eff2),
            muted: rgb(0xa5a6b1),
            edge: rgb(0x2a2b32),
            hover: rgb(0x282930),
            accent: rgb(0xff917a),
            faint: rgb(0x858793),
        }
    }
}
pub fn style(ctx: &Context, light: bool) {
    let c = colors(light);
    let mut v = if light {
        Visuals::light()
    } else {
        Visuals::dark()
    };
    v.text_cursor.blink = false;
    v.override_text_color = Some(c.ink);
    v.panel_fill = c.bg;
    v.window_fill = c.raised;
    v.extreme_bg_color = c.bg;
    v.window_stroke = Stroke::new(1_f32, c.edge);
    v.selection.bg_fill = c.accent.gamma_multiply(0.24);
    v.selection.stroke = Stroke::new(1.5_f32, c.accent);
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
        s.spacing.button_padding = vec2(8., 5.);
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
pub fn welcome(ui: &mut Ui, center: Pos2, t: f32, c: Palette) -> Response {
    let at = center - vec2(54., 0.);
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
        center + vec2(4., -2.),
        Align2::LEFT_CENTER,
        "Molt",
        bold(43.),
        c.ink,
    );
    response
}
pub const LANDING: Pos2 = pos2(30., 29.);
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
            bold(52. * k),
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
}
pub fn icon(p: &Painter, c: Pos2, glyph: Icon, color: Color32) {
    let stroke = Stroke::new(1.55_f32, color);
    let q = |x, y| c + vec2(x, y);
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
            ring(q(-4., -5.), 2.);
            ring(q(-4., 5.), 2.);
            ring(q(4., -5.), 2.);
            path(&[(-4., -3.), (-4., 3.), (-2., 1.), (3., 0.), (4., -3.)]);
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
                p.circle_filled(q(n, 0.), 1.35, color);
            }
        }
        Icon::Down => path(&[(-4., -2.), (0., 2.), (4., -2.)]),
        Icon::Panel => {
            p.rect_stroke(
                Rect::from_center_size(c, vec2(16., 13.)),
                2.,
                stroke,
                StrokeKind::Middle,
            );
            path(&[(-2., -6.), (-2., 6.)]);
        }
    }
}
