//! Deterministic 1× reference images of the desktop, without a GPU or OS window.
use super::*;
use eframe::icon_data::IconDataExt;
use epaint::{Primitive, Vertex};
use std::{collections::HashMap, fs};

// Sample the actual clipped egui triangles, including the bundled glyph atlas
// and sprite textures. Nearest sampling avoids driver-specific filtering.
fn triangle(canvas: &mut ColorImage, clip: Rect, tex: &ColorImage, [a, b, c]: [Vertex; 3]) {
    let cross = |u: Vec2, v: Vec2| u.x * v.y - u.y * v.x;
    let ab = b.pos - a.pos;
    let ac = c.pos - a.pos;
    let area = cross(ab, ac);
    if area == 0. {
        return;
    }
    let bounds = Rect::from_points(&[a.pos, b.pos, c.pos]).intersect(clip);
    let solid = a.color == b.color && a.color == c.color && a.uv == b.uv && a.uv == c.uv;
    for y in bounds.top().round() as usize..bounds.bottom().round() as usize {
        for x in bounds.left().round() as usize..bounds.right().round() as usize {
            let delta = pos2(x as f32 + 0.5, y as f32 + 0.5) - a.pos;
            let u = cross(delta, ac) / area;
            let v = cross(ab, delta) / area;
            if u < 0. || v < 0. || u + v > 1. {
                continue;
            }
            let pixel = if solid && a.uv == epaint::WHITE_UV {
                a.color
            } else {
                let uv = a.uv + (b.uv - a.uv) * u + (c.uv - a.uv) * v;
                let sample = |t: f32, n: usize| ((t * n as f32) as usize).min(n - 1);
                let [r, g, b, alpha] = [0, 1, 2, 3].map(|i| {
                    (a.color[i] as f32 * (1. - u - v)
                        + b.color[i] as f32 * u
                        + c.color[i] as f32 * v)
                        .round() as u8
                });
                tex[(sample(uv.x, tex.width()), sample(uv.y, tex.height()))]
                    * Color32::from_rgba_premultiplied(r, g, b, alpha)
            };
            let dest = &mut canvas[(x, y)];
            *dest = if pixel.a() == 255 {
                pixel
            } else {
                dest.blend(pixel)
            };
        }
    }
}

fn render(ctx: &Context, mut output: FullOutput, size: Vec2) -> IconData {
    let mut textures = HashMap::<TextureId, ColorImage>::new();
    for (id, delta) in output.textures_delta.set {
        let ImageData::Color(image) = delta.image;
        if let Some([left, top]) = delta.pos {
            let target = textures.get_mut(&id).unwrap();
            for (y, row) in image.pixels.chunks_exact(image.width()).enumerate() {
                let start = (top + y) * target.width() + left;
                target.pixels[start..start + row.len()].copy_from_slice(row);
            }
        } else {
            textures.insert(id, (*image).clone());
        }
    }
    // The only platform-specific text in these views is the modifier legend.
    output.shapes.retain(|s| !matches!(&s.shape, Shape::Text(t) if matches!(t.galley.text(), "⌘N"|"⌘K"|"Ctrl+N"|"Ctrl+K")));
    let mut canvas = ColorImage::filled([size.x as usize, size.y as usize], Color32::TRANSPARENT);
    let screen = Rect::from_min_size(Pos2::ZERO, size);
    for item in ctx.tessellate(output.shapes, 1.) {
        let Primitive::Mesh(mesh) = item.primitive else {
            panic!("unexpected paint callback")
        };
        let clip = screen.intersect(item.clip_rect);
        for i in mesh.indices.as_chunks::<3>().0 {
            triangle(
                &mut canvas,
                clip,
                &textures[&mesh.texture_id],
                i.map(|idx| mesh.vertices[idx as usize]),
            );
        }
    }
    IconData {
        width: size.x as u32,
        height: size.y as u32,
        rgba: canvas
            .pixels
            .into_iter()
            .flat_map(|c| c.to_array())
            .collect(),
    }
}

#[test]
fn packaging_visual_baselines() {
    let dir = Path::new("target/visual");
    fs::create_dir_all(dir).unwrap();
    let mut changes = vec![];
    for (scene, size) in [
        ("welcome", vec2(810., 580.)),
        ("missing", vec2(1280., 840.)),
        ("conversation", vec2(1920., 1080.)),
    ] {
        for light in [false, true] {
            let ctx = Context::default();
            // Pin the window-button inset and composer shortcut on every runner.
            ctx.set_os(os::OperatingSystem::Mac);
            let mut app = Molt::new(&ctx, (scene != "welcome").then(|| "Harbor".into()));
            app.splash = None;
            app.setup.missing_tools();
            app.prefs.reduced = true;
            app.prefs.light = light;
            crate::art::style(&ctx, light);
            if scene == "missing" {
                app.open_models();
            } else if scene == "conversation" {
                app.prefs.font = 18;
                let chat = &mut app.chats[0];
                chat.session
                    .submit("Where should we test the retry limit?".into(), None);
                let result = json!({"type":"result","subtype":"success","is_error":false,"stop_reason":"end_turn","result":"## Retry policy\nUse a local fixture.\n- Check the last attempt.\n- Verify that cancellation stops the loop."});
                chat.session
                    .receive(Completion::parse(&result.to_string()).map(Reply::Model));
                chat.draft =
                    "What happens if the connection closes?\nLeave the working tree unchanged."
                        .into();
                app.activity = Some(0);
            }
            let mut output = FullOutput::default();
            for _ in 0..8 {
                output.append(ctx.run(
                    RawInput {
                        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, size)),
                        ..Default::default()
                    },
                    |ctx| app.show(ctx),
                ));
            }
            assert!(app.workers.is_empty());
            let actual = render(&ctx, output, size);
            let name = format!("{scene}-{}.png", if light { "light" } else { "dark" });
            fs::write(dir.join(&name), actual.to_png_bytes().unwrap()).unwrap();
            let path = Path::new("tests/visual").join(&name);
            let Ok(bytes) = fs::read(path) else {
                changes.push(format!("{name}: missing"));
                continue;
            };
            let expected = eframe::icon_data::from_png_bytes(&bytes).unwrap();
            assert_eq!(
                (actual.width, actual.height),
                (expected.width, expected.height)
            );
            let changed = actual
                .rgba
                .as_chunks::<4>()
                .0
                .iter()
                .zip(expected.rgba.as_chunks::<4>().0)
                .filter(|(a, b)| a.iter().zip(*b).any(|(x, y)| x.abs_diff(*y) > 4))
                .count();
            if changed > 32 {
                changes.push(format!("{name}: {changed} pixels"));
            }
        }
    }
    assert!(
        changes.is_empty(),
        "Review target/visual vs tests/visual: {changes:?}"
    );
}

// Exercise the actual painted glyphs and hit target together, independent of
// native display scaling. Keep synthetic frames for manual comparison only.
#[test]
fn queue_review_handoff_keeps_the_painted_undo_button_in_place() {
    let dir = Path::new("target/visual");
    fs::create_dir_all(dir).unwrap();
    for size in [vec2(810., 580.), vec2(1280., 840.)] {
        let mut captures = Vec::new();
        for review in [false, true] {
            let ctx = Context::default();
            let mut app = Molt::new(&ctx, Some("Harbor".into()));
            app.splash = None;
            app.setup.fixture();
            app.prefs.reduced = true;
            let chat = &mut app.chats[0];
            chat.session.submit("Show the proposed check.".into(), None);
            chat.queued = Some("Follow up later".into());
            chat.draft = "東京 café 🦀".into();
            let _worker = if review {
                chat.session.receive(Ok(Reply::Model(Completion::shell(
                    "echo REVIEW-90".into(),
                    17,
                ))));
                None
            } else {
                Some(super::followup::worker(&mut app, false))
            };
            let mut output = FullOutput::default();
            for _ in 0..6 {
                output.append(ctx.run(
                    RawInput {
                        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, size)),
                        ..Default::default()
                    },
                    |ctx| app.show(ctx),
                ));
            }
            let label = bounds(&output, "Undo queue");
            let image = render(&ctx, output, size);
            let state = if review { "review" } else { "running" };
            fs::write(
                dir.join(format!("queue-{}-{state}.png", size.x)),
                image.to_png_bytes().unwrap(),
            )
            .unwrap();
            let mut pixels = vec![];
            for y in label.top().floor() as usize..label.bottom().ceil() as usize {
                let row = y * image.width as usize;
                pixels.extend_from_slice(
                    &image.rgba[(row + label.left().floor() as usize) * 4
                        ..(row + label.right().ceil() as usize) * 4],
                );
            }
            let (rgba, _) = pixels.as_chunks::<4>();
            assert!(rgba.iter().any(|px| *px != rgba[0]));
            captures.push((label, pixels));
        }
        assert_eq!(captures[0].0, captures[1].0);
        assert!(
            captures[0].1 == captures[1].1,
            "Undo label changed on review arrival"
        );
    }
}
