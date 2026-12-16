use super::*;
use crate::backend::capture::encode_rgba;
use crate::{
    demo::display_samples,
    ink::{Ink, Tone},
};
use serde_json::json;

fn output(id: u32, name: &str, x: i32, y: i32, width: u32, height: u32) -> Output {
    Output {
        name: name.into(),
        id,
        primary: id == 1,
        rotation: 1,
        rect: Rect {
            x,
            y,
            width,
            height,
        },
    }
}

fn fixture() -> Vec<Output> {
    let mut portrait = output(2, "HDMI-A-0", 0, 0, 1080, 1920);
    portrait.rotation = 2;
    canonicalize(vec![
        portrait,
        output(1, "DisplayPort-0", 1080, 207, 1920, 1080),
        output(3, "DisplayPort-1", 3000, 207, 1920, 1080),
        output(4, "DisplayPort-2", 1720, 1287, 640, 480),
    ])
    .unwrap()
}

fn video(layout: &Layout, x: i32, y: i32) -> Cursor {
    let (x, y) = layout.video_point((x, y));
    Cursor {
        x: x.round() as u32,
        y: y.round() as u32,
    }
}

#[test]
fn signed_bounds_half_open_edges_and_round_trip() -> Result<()> {
    let outputs = fixture();
    let all = Layout::resolve(&outputs, &Monitors::All)?;
    assert_eq!(all.bounds.size(), (4920, 1920));
    assert_eq!((all.screen.width, all.screen.height), (1846, 720));
    assert!(all.contains((2000, 1500)));
    assert!(!all.contains((4000, 1500)));
    assert_eq!(
        all.regions
            .iter()
            .find(|o| o.rect.contains((3000, 500)))
            .unwrap()
            .name,
        "DisplayPort-1"
    );
    let p = all.position(video(&all, 2000, 1500))?;
    assert_eq!(
        outputs.iter().find(|o| o.rect.contains(p)).unwrap().name,
        "DisplayPort-2"
    );
    assert!(all.position(video(&all, 4000, 1500)).is_err());
    let one = Layout::resolve(&outputs, &Monitors::Select("DisplayPort-0".into()))?;
    assert_eq!(one.screen.width, 1280);
    assert_eq!(one.position(Cursor::center(one.screen))?, (2040, 747));
    assert_eq!(
        one.bounds,
        Layout::resolve(&outputs, &Monitors::Primary)?.bounds
    );
    for (vx, vy, x, y) in [
        (0, 0, 1080, 207),
        (1279, 0, 2999, 207),
        (0, 719, 1080, 1286),
        (1279, 719, 2999, 1286),
    ] {
        let c = Cursor { x: vx, y: vy };
        let actual = one.position(c)?;
        assert!(actual.0.abs_diff(x) <= 1 && actual.1.abs_diff(y) <= 1);
        assert_eq!(video(&one, actual.0, actual.1), c);
    }
    Ok(())
}

#[test]
fn relative_motion_and_drags_validate_the_whole_path() -> Result<()> {
    let layout = Layout::resolve(&fixture(), &Monitors::All)?;
    let a = video(&layout, 2000, 500);
    let b = a.resolve(&json!({"x":{"relative":500}}), layout.screen, true)?;
    layout.check_segment(a, b)?;
    let in_gap = b.resolve(&json!({"y":{"absolute":560}}), layout.screen, true)?;
    assert!(layout.position(in_gap).is_err());
    assert!(a.resolve(&json!({"x":-1}), layout.screen, true).is_err());
    assert!(
        a.resolve(&json!({"y":{"relative":2000}}), layout.screen, true)
            .is_err()
    );
    let left = video(&layout, 500, 1600);
    let small = video(&layout, 2000, 1600);
    assert!(layout.position(left).is_ok() && layout.position(small).is_ok());
    assert!(layout.check_segment(left, small).is_err());
    let narrow = Layout::resolve(
        &[
            output(1, "L", 0, 0, 1000, 720),
            output(2, "R", 1001, 0, 1001, 720),
        ],
        &Monitors::All,
    )?;
    assert!(
        narrow
            .check_segment(Cursor { x: 500, y: 40 }, Cursor { x: 1357, y: 40 })
            .is_err()
    );
    Ok(())
}

#[test]
fn mixed_dpi_odd_pixels_negative_origins_and_mirrors() -> Result<()> {
    // Root pixels already include DPI/rotation. There is no global scale to multiply.
    let mut list = vec![
        output(1, "L", 0, 0, 1365, 767),
        output(2, "HiDPI", -2560, -800, 2560, 1440),
        output(3, "clone", 0, 0, 1365, 767),
    ];
    let all = Layout::resolve(&list, &Monitors::All)?;
    assert_eq!(all.regions.len(), 2);
    assert_eq!(
        all.bounds,
        Rect {
            x: -2560,
            y: -800,
            width: 3925,
            height: 1567
        }
    );
    assert_eq!(all.position(Cursor { x: 0, y: 0 })?, (-2560, -800));
    let at = all.position(video(&all, -1800, -200))?;
    assert!(at.0.abs_diff(-1800) <= 1 && at.1.abs_diff(-200) <= 1);
    assert_eq!(all.screen.width % 2, 0);
    let mirrored = Layout::resolve(&list, &Monitors::Select("clone".into()))?;
    assert_eq!(mirrored.regions[0].name, "clone");
    list.reverse();
    let mut canonical = canonicalize(list.clone())?;
    list.rotate_right(1);
    assert_eq!(canonical, canonicalize(list)?);
    let original = canonical.clone();
    canonical[0].primary = false;
    canonical[1].primary = true;
    assert_ne!(original, canonicalize(canonical.clone())?);
    assert_ne!(
        Layout::resolve(&canonical, &Monitors::Primary)?.bounds,
        original[0].rect
    );
    canonical[1].rotation = 4;
    assert_ne!(original[1].rotation, canonical[1].rotation);
    canonical.remove(1);
    assert!(Layout::resolve(&canonical, &Monitors::Select("HiDPI".into())).is_err());
    Ok(())
}

#[test]
fn fail_closed_for_invalid_names_sizes_and_encoder_limits() {
    assert!(canonicalize(vec![]).is_err());
    assert!(
        canonicalize(vec![
            output(1, "dup", 0, 0, 300, 300),
            output(2, "dup", 100, 100, 300, 300)
        ])
        .is_err()
    );
    for (w, h) in [
        (0, 100),
        (65535, 65535),
        (u32::MAX, 720),
        (10000, 10000),
        (3841, 720),
    ] {
        assert!(Layout::resolve(&[output(1, "A", 0, 0, w, h)], &Monitors::All).is_err());
    }
}

#[test]
fn selected_regions_only_and_jpeg_preserves_arrangement_and_black_gaps() -> Result<()> {
    let outputs = fixture();
    let palette = [
        [240, 10, 10, 255],
        [10, 240, 10, 255],
        [10, 10, 240, 255],
        [240, 200, 10, 255],
    ];
    for target in [Monitors::All, Monitors::Primary] {
        let layout = Layout::resolve(&outputs, &target)?;
        let mut reads = vec![];
        let image = layout.compose(|rect| {
            let index = outputs.iter().find(|o| o.rect == rect).unwrap().id as usize - 1;
            reads.push(index);
            Ok(RgbaImage::from_pixel(
                rect.width,
                rect.height,
                Rgba(palette[index]),
            ))
        })?;
        let jpeg = encode_rgba(image, layout.screen, None, None)?;
        let decoded = image::load_from_memory(&jpeg)?.to_rgb8();
        assert_eq!(decoded.dimensions(), (layout.screen.width, 720));
        if target == Monitors::Primary {
            assert_eq!(reads, [0]);
            assert!(
                decoded
                    .pixels()
                    .all(|p| p[0] > 220 && p[1] < 20 && p[2] < 20)
            );
        } else {
            reads.sort_unstable();
            assert_eq!(reads, [0, 1, 2, 3]);
            for (i, (x, y)) in [
                (2040, 747),
                (540, 960),
                (3960, 747),
                (2000, 1500),
                (4000, 1500),
            ]
            .into_iter()
            .enumerate()
            {
                let c = video(&layout, x, y);
                let expected = palette.get(i).copied().unwrap_or_default();
                let pixel = decoded.get_pixel(c.x, c.y);
                assert!(
                    (0..3).all(|j| pixel[j].abs_diff(expected[j]) < 10),
                    "{pixel:?} != {expected:?}"
                );
            }
        }
        assert!(layout.compose(|_| Ok(RgbaImage::new(2, 1))).is_err());
    }
    Ok(())
}

#[test]
fn one_ink_canvas_clips_gaps_crosses_seams_and_keeps_labels_visible() -> Result<()> {
    let layout = Layout::resolve(&fixture(), &Monitors::All)?;
    let mut ink = Ink::new(layout.screen.width, layout.screen.height);
    ink.apply(
        &json!({"type":"computer.ink","tool":"pen","size":6,"points":[[1060,188],[1200,188]]}),
    )?;
    ink.apply(&json!({"type":"computer.ink","tool":"pen","size":8,"points":[[0,560],[1845,560]]}))?;
    ink.set_status("On primary".into(), Tone::Info);
    let image = layout.paint(&ink)?;
    let alpha = |x, y| image.pixel(x, y).unwrap().alpha();
    assert!(alpha(2995, 500) > 0 && alpha(3005, 500) > 0);
    assert_eq!(alpha(1200, 500), 0);
    assert!(alpha(2000, 1493) > 0);
    assert_eq!(alpha(4000, 1493), 0);
    assert!(alpha(2040, 240) > 0);
    assert_eq!(alpha(2460, 40), 0);
    ink.reset();
    let samples = display_samples(&layout);
    assert_eq!(samples.len(), 8);
    for cmd in &samples {
        ink.apply(cmd)?;
    }
    let image = layout.paint(&ink)?;
    for (i, region) in layout.regions.iter().enumerate() {
        assert_eq!(samples[2 * i + 1]["text"], region.name);
        let r = region.rect;
        for x in [r.x as u32 + 5, r.x as u32 + r.width - 5] {
            assert!(
                image.pixel(x, r.y as u32 + r.height / 2).unwrap().alpha() > 0,
                "Missing outline near edge of {}",
                region.name
            );
        }
        let x = r.x as u32 + r.width / 8;
        let y = r.y as u32 + r.height * 45 / 100;
        assert!(
            (y..y + 50).any(|row| image.pixel(x, row).unwrap().alpha() > 0),
            "no label on {}",
            region.name
        );
    }
    ink.apply(&json!({"type":"annotations.clear"}))?;
    assert!(layout.paint(&ink)?.data().iter().all(|&n| n == 0));
    Ok(())
}

#[test]
fn replies_survive_missing_points_and_gaps_and_callouts_stay_on_one_screen() -> Result<()> {
    let layout = Layout::resolve(&fixture(), &Monitors::All)?;
    let mut ink = Ink::new(layout.screen.width, layout.screen.height);
    let gap = video(&layout, 4000, 1500);
    for points in [
        json!([[gap.x, gap.y]]),
        json!([]),
        json!([[2000, 2000]]),
        json!(["bad"]),
    ] {
        let answer =
            json!({"type":"computer.ink","tool":"text1","text":"Here I am","points":points});
        assert_eq!(ink.caption(&answer, &layout)?, Some("Here I am"));
        let label =
            json!({"type":"computer.ink","tool":"text1","text":"@label Here","points":points});
        assert_eq!(ink.caption(&label, &layout)?, Some("Here"));
    }
    assert!(layout.paint(&ink)?.data().iter().all(|&b| b == 0));
    let edge = video(&layout, 2356, 1760);
    let label = json!({"type":"computer.ink","tool":"text1","text":"@label Settings","points":[[edge.x,edge.y]]});
    assert_eq!(ink.caption(&label, &layout)?, None);
    let image = layout.paint(&ink)?;
    let small = fixture()
        .into_iter()
        .find(|o| o.name == "DisplayPort-2")
        .unwrap()
        .rect;
    let mut pixels = 0;
    for (i, p) in image.pixels().iter().enumerate() {
        if p.alpha() > 0 {
            let pos = (
                i as i32 % image.width() as i32,
                i as i32 / image.width() as i32,
            );
            assert!(small.contains(pos), "Caption spilled to {pos:?}");
            pixels += 1;
        }
    }
    assert!(pixels > 100);
    let context = layout.model_context();
    assert_eq!(context.matches('[').count(), 4);
    assert!(!context.contains("DisplayPort"));
    Ok(())
}
