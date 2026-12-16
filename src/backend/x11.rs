//! One XRandR snapshot for capture, ink and input. Coordinates are root pixels,
//! never toolkit points or xcap's rounded, DPI-adjusted monitor coordinates.
#[cfg(test)]
mod tests;
use std::sync::{Arc, Mutex};

use anyhow::{Context, Result, ensure};
use image::{Rgba, RgbaImage};
use x11rb::{
    connection::Connection,
    protocol::{
        randr::{ConnectionExt as _, NotifyMask, SetConfig},
        xproto::{AtomEnum, ConnectionExt as _, ImageFormat, ImageOrder, VisualClass},
    },
    rust_connection::RustConnection,
};

use super::capture::scale_screen;
use crate::{cursor::Cursor, options::Monitors, protocol::Screen};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Rect {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
}

impl Rect {
    pub fn contains(self, (x, y): (i32, i32)) -> bool {
        x >= self.x
            && y >= self.y
            && x.abs_diff(self.x) < self.width
            && y.abs_diff(self.y) < self.height
    }

    pub fn size(self) -> (u32, u32) {
        (self.width, self.height)
    }

    fn validate(self) -> Result<()> {
        for (start, size) in [(self.x, self.width), (self.y, self.height)] {
            ensure!(
                i16::try_from(start).is_ok()
                    && (1..=i16::MAX as u32).contains(&size)
                    && start + size as i32 - 1 <= i32::from(i16::MAX),
                "Display coordinates exceed the X11 range"
            );
        }
        ensure!(
            u64::from(self.width) * u64::from(self.height) <= 64 * 1024 * 1024,
            "X11 desktop exceeds 64 megapixels"
        );
        Ok(())
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Output {
    pub name: String,
    pub rect: Rect,
    pub primary: bool,
    pub rotation: u16,
    pub id: u32,
}

impl Output {
    pub fn label(&self) -> String {
        let primary = if self.primary { " · primary" } else { "" };
        format!(
            "{}  {}×{}{}",
            self.name, self.rect.width, self.rect.height, primary
        )
    }
}

fn canonicalize(mut list: Vec<Output>) -> Result<Vec<Output>> {
    ensure!(!list.is_empty(), "No active X11 outputs");
    list.sort_by(|a, b| {
        b.primary
            .cmp(&a.primary)
            .then(a.name.cmp(&b.name))
            .then(a.id.cmp(&b.id))
    });
    ensure!(
        list.iter().filter(|o| o.primary).count() <= 1,
        "Ambiguous X11 primary output"
    );
    // Servers such as Xvfb do not designate a primary. Use a stable connector,
    // independent of enumeration order, and show it in the list.
    list[0].primary = true;
    for (i, output) in list.iter().enumerate() {
        let name = &output.name;
        ensure!(
            matches!(name.parse::<Monitors>(), Ok(Monitors::Select(_)))
                && !list[..i]
                    .iter()
                    .any(|other| other.name == *name || other.id == output.id),
            "Ambiguous or invalid X11 output name {name:?}"
        );
    }
    Ok(list)
}

fn query(conn: &RustConnection, root: u32) -> Result<Vec<Output>> {
    let primary = conn.randr_get_output_primary(root)?.reply()?.output;
    let monitors = conn.randr_get_monitors(root, true)?.reply()?;
    let mut outputs = Vec::new();
    for id in monitors
        .monitors
        .iter()
        .flat_map(|m| m.outputs.iter().copied())
    {
        let monitor = monitors
            .monitors
            .iter()
            .find(|m| m.outputs.contains(&id))
            .context("X11 layout changed during enumeration")?;
        let info = conn.randr_get_output_info(id, 0u32)?.reply()?;
        ensure!(
            info.status == SetConfig::SUCCESS && info.crtc != 0,
            "X11 output changed during enumeration"
        );
        let crtc = conn.randr_get_crtc_info(info.crtc, 0u32)?.reply()?;
        ensure!(
            crtc.status == SetConfig::SUCCESS && crtc.mode != 0,
            "Inactive X11 CRTC"
        );
        // GetMonitors gives the actual root extent after rotation and scaling.
        // A manually grouped monitor can contain several distinct connectors.
        let (x, y, width, height) = if monitor.outputs.len() == 1 {
            (monitor.x, monitor.y, monitor.width, monitor.height)
        } else {
            (crtc.x, crtc.y, crtc.width, crtc.height)
        };
        outputs.push(Output {
            id,
            name: String::from_utf8(info.name).context("Invalid X11 connector name")?,
            primary: id == primary,
            rect: Rect {
                x: x.into(),
                y: y.into(),
                width: width.into(),
                height: height.into(),
            },
            rotation: crtc.rotation.into(),
        });
    }
    ensure!(
        outputs.len()
            == monitors
                .monitors
                .iter()
                .map(|m| m.outputs.len())
                .sum::<usize>(),
        "X11 layout changed during enumeration"
    );
    canonicalize(outputs)
}

pub(crate) fn outputs() -> Result<Vec<Output>> {
    let (conn, screen) = RustConnection::connect(None).context("Cannot open X11 display")?;
    query(&conn, conn.setup().roots[screen].root)
}

pub fn list() -> Result<()> {
    for output in outputs()? {
        let Rect {
            x,
            y,
            width,
            height,
        } = output.rect;
        println!(
            "{}\t{width}x{height}\t{x:+}{y:+}\t{}",
            output.name,
            if output.primary { "primary" } else { "-" }
        );
    }
    Ok(())
}

pub(crate) struct Layout {
    pub regions: Vec<Output>,
    pub bounds: Rect,
    pub screen: Screen,
}

impl Layout {
    pub fn resolve(outputs: &[Output], target: &Monitors) -> Result<Self> {
        let mut regions = Vec::new();
        for (index, output) in outputs.iter().enumerate() {
            let selected = match target {
                Monitors::Focused | Monitors::Primary => output.primary,
                Monitors::All => true,
                Monitors::Select(name) => {
                    name.trim() == output.name
                        || name.trim().parse::<usize>().ok() == Some(index + 1)
                            && !outputs.iter().any(|o| o.name == name.trim())
                }
            };
            if selected && !regions.iter().any(|r: &Output| r.rect == output.rect) {
                output.rect.validate()?;
                regions.push(output.clone());
            }
        }
        ensure!(
            !regions.is_empty(),
            "Display '{target}' is unavailable. Select another display or use --list-displays"
        );
        let x = regions.iter().map(|o| o.rect.x).min().unwrap();
        let y = regions.iter().map(|o| o.rect.y).min().unwrap();
        let width = regions
            .iter()
            .map(|o| o.rect.x.abs_diff(x) + o.rect.width)
            .max()
            .unwrap();
        let height = regions
            .iter()
            .map(|o| o.rect.y.abs_diff(y) + o.rect.height)
            .max()
            .unwrap();
        let bounds = Rect {
            x,
            y,
            width,
            height,
        };
        bounds.validate()?;
        let screen = scale_screen(width, height)?;
        ensure!(
            screen.width <= 3840,
            "Desktop would require {}×720. OpenH264 supports up to 3840 pixels wide. Select one display",
            screen.width
        );
        Ok(Self {
            regions,
            bounds,
            screen,
        })
    }

    pub fn model_context(&self) -> String {
        let mut text = String::from(
            " Visible screen rectangles in video pixels (left,top to right,bottom inclusive):",
        );
        for output in &self.regions {
            let r = output.rect;
            // Input uses round-to-nearest before the half-open bounds check.
            let edge = |p: i32, origin: i32, span: u32, video: u32| {
                (((f64::from(p - origin) - 0.5) * f64::from(video) / f64::from(span)).ceil() as i32)
                    .clamp(0, video as i32)
            };
            let x = |p| edge(p, self.bounds.x, self.bounds.width, self.screen.width);
            let y = |p| edge(p, self.bounds.y, self.bounds.height, self.screen.height);
            text.push_str(&format!(
                " [{},{} to {},{}]",
                x(r.x),
                y(r.y),
                x(r.x + r.width as i32) - 1,
                y(r.y + r.height as i32) - 1
            ));
        }
        text.push_str(". Avoid the gaps between these screens. Never click or type into the Freefall controls. Focus the requested application before typing.");
        text
    }

    pub fn contains(&self, p: (i32, i32)) -> bool {
        self.regions.iter().any(|r| r.rect.contains(p))
    }

    pub fn position(&self, cursor: Cursor) -> Result<(i32, i32)> {
        ensure!(
            cursor.x < self.screen.width && cursor.y < self.screen.height,
            "Outside video frame"
        );
        let (x, y) = cursor.scale(self.screen, self.bounds.size());
        let p = (x + self.bounds.x, y + self.bounds.y);
        ensure!(
            self.contains(p),
            "Target {p:?} is in a gap between displays"
        );
        Ok(p)
    }

    pub fn video_point(&self, (x, y): (i32, i32)) -> (f64, f64) {
        let b = self.bounds;
        (
            f64::from(x - b.x) * f64::from(self.screen.width) / f64::from(b.width),
            f64::from(y - b.y) * f64::from(self.screen.height) / f64::from(b.height),
        )
    }

    // Check the pixels between injected samples too, even for a one-pixel gap.
    pub fn check_segment(&self, from: Cursor, to: Cursor) -> Result<()> {
        let (x, y) = self.position(from)?;
        let (u, v) = self.position(to)?;
        let steps = x.abs_diff(u).max(y.abs_diff(v));
        for i in 1..steps {
            let t = f64::from(i) / f64::from(steps);
            let p = (
                x + (f64::from(u - x) * t).round() as i32,
                y + (f64::from(v - y) * t).round() as i32,
            );
            ensure!(self.contains(p), "Drag crosses a gap between displays");
        }
        Ok(())
    }

    // Render in video space once so strokes can cross a seam. Remove ink in
    // uncovered runs before X11 builds either the alpha or the binary mask.
    pub fn paint(&self, ink: &crate::ink::Ink) -> Result<tiny_skia::Pixmap> {
        let b = self.bounds;
        let anchor = self.regions[0].rect;
        let mut pixels =
            tiny_skia::Pixmap::new(b.width, b.height).context("Cannot allocate X11 ink buffer")?;
        ink.paint_with_status(
            &mut pixels,
            b.width as i32,
            b.height as i32,
            (anchor.x - b.x, anchor.y - b.y, anchor.width as i32),
        )?;
        if self.regions.len() > 1 {
            let mut runs = Vec::with_capacity(self.regions.len());
            for (i, row) in pixels
                .data_mut()
                .chunks_exact_mut(b.width as usize * 4)
                .enumerate()
            {
                runs.clear();
                let y = b.y + i as i32;
                for output in &self.regions {
                    let r = output.rect;
                    if r.contains((r.x, y)) {
                        let left = (r.x - b.x) as usize * 4;
                        runs.push((left, left + r.width as usize * 4));
                    }
                }
                runs.sort_unstable();
                let mut end = 0;
                for &(left, right) in &runs {
                    if left > end {
                        row[end..left].fill(0);
                    }
                    end = end.max(right);
                }
                row[end..].fill(0);
            }
        }
        Ok(pixels)
    }

    fn compose(&self, mut read: impl FnMut(Rect) -> Result<RgbaImage>) -> Result<RgbaImage> {
        let mut frame = None;
        for region in &self.regions {
            let r = region.rect;
            let pixels = read(r)?;
            ensure!(
                pixels.dimensions() == r.size(),
                "X11 capture size changed. Reconnect"
            );
            if self.regions.len() == 1 {
                return Ok(pixels);
            }
            let image = frame.get_or_insert_with(|| {
                RgbaImage::from_pixel(self.bounds.width, self.bounds.height, Rgba([0, 0, 0, 255]))
            });
            image::imageops::replace(
                image,
                &pixels,
                i64::from(r.x - self.bounds.x),
                i64::from(r.y - self.bounds.y),
            );
        }
        frame.context("No selected X11 outputs")
    }
}

// Subscribe before enumerating. Once invalidated this snapshot stays invalid,
// even if the user plugs the same display back in at the same position.
pub(crate) struct Desktop {
    pub layout: Layout,
    conn: RustConnection,
    root: u32,
    primary: u32,
    stale: Mutex<bool>,
}

impl Desktop {
    pub fn open(target: &Monitors) -> Result<Arc<Self>> {
        let (conn, screen) = RustConnection::connect(None).context("Cannot open X11 display")?;
        let setup = conn.setup();
        let root = &setup.roots[screen];
        ensure!(
            setup.image_byte_order == ImageOrder::LSB_FIRST
                && matches!(root.root_depth, 24 | 32)
                && setup
                    .pixmap_formats
                    .iter()
                    .any(|f| f.depth == root.root_depth && f.bits_per_pixel == 32)
                && root
                    .allowed_depths
                    .iter()
                    .flat_map(|d| &d.visuals)
                    .any(|v| v.visual_id == root.root_visual
                        && v.class == VisualClass::TRUE_COLOR
                        && (v.red_mask, v.green_mask, v.blue_mask) == (0xff0000, 0xff00, 0xff)),
            "X11 capture requires a little-endian TrueColor desktop"
        );
        let root = root.root;
        conn.randr_select_input(
            root,
            NotifyMask::SCREEN_CHANGE
                | NotifyMask::CRTC_CHANGE
                | NotifyMask::OUTPUT_CHANGE
                | NotifyMask::RESOURCE_CHANGE,
        )?
        .check()?;
        while conn.poll_for_event()?.is_some() {}
        let primary = conn.randr_get_output_primary(root)?.reply()?.output;
        let outputs = query(&conn, root)?;
        let layout = Layout::resolve(&outputs, target)?;
        let desktop = Arc::new(Self {
            layout,
            root,
            conn,
            primary,
            stale: Mutex::new(false),
        });
        desktop.check()?;
        Ok(desktop)
    }

    pub fn pointer(&self) -> Result<(i32, i32)> {
        let point = self.conn.query_pointer(self.root)?.reply()?;
        Ok((point.root_x.into(), point.root_y.into()))
    }

    // WM_CLASS belongs to the client, not necessarily the focused child or
    // the window manager's frame. Check at injection time on the input worker.
    pub fn check_target(&self, keyboard: bool) -> Result<()> {
        let focus = if keyboard {
            self.conn.get_input_focus()?.reply()?.focus
        } else {
            1
        };
        // PointerRoot (1) dispatches keyboard events under the pointer.
        let under_pointer = focus == 1 || focus == self.root;
        let mut window = if under_pointer { self.root } else { focus };
        for _ in 0..64 {
            if under_pointer {
                window = self.conn.query_pointer(window)?.reply()?.child;
            }
            if window == 0 || window == self.root {
                return Ok(());
            }
            let prop = self
                .conn
                .get_property(false, window, AtomEnum::WM_CLASS, AtomEnum::STRING, 0, 256)?
                .reply()?;
            ensure!(
                !prop
                    .value
                    .split(|b| *b == 0)
                    .any(|part| part == b"freefall-bar"),
                "Freefall controls are protected. Focus the destination app first"
            );
            if !under_pointer {
                window = self.conn.query_tree(window)?.reply()?.parent;
            }
        }
        anyhow::bail!("Unable to verify the X11 input target")
    }

    fn changed(&self) -> Result<bool> {
        use x11rb::protocol::Event;
        while let Some(event) = self.conn.poll_for_event()? {
            if matches!(
                event,
                Event::RandrScreenChangeNotify(_) | Event::RandrNotify(_)
            ) {
                return Ok(true);
            }
        }
        Ok(false)
    }

    pub fn check(&self) -> Result<()> {
        let mut stale = self.stale.lock().unwrap();
        if !*stale {
            // A round trip orders all earlier RandR notifications before this check.
            *stale = true;
            if self
                .conn
                .randr_get_output_primary(self.root)?
                .reply()?
                .output
                == self.primary
                && !self.changed()?
            {
                *stale = false;
            }
        }
        ensure!(
            !*stale,
            "X11 display layout changed. Check the selection and reconnect"
        );
        Ok(())
    }

    pub fn capture(&self) -> Result<RgbaImage> {
        self.check()?;
        // Pin each read to the validated root rectangle. xcap.capture_image()
        // looks up the connector again and could follow it onto a new layout.
        let frame = self.layout.compose(|r| {
            let reply = self
                .conn
                .get_image(
                    ImageFormat::Z_PIXMAP,
                    self.root,
                    r.x as i16,
                    r.y as i16,
                    r.width as u16,
                    r.height as u16,
                    u32::MAX,
                )?
                .reply()?;
            let mut bytes = reply.data;
            ensure!(
                bytes.len() == r.width as usize * r.height as usize * 4,
                "Unexpected X11 capture length"
            );
            for px in bytes.as_chunks_mut::<4>().0 {
                px.swap(0, 2);
                px[3] = 255;
            }
            RgbaImage::from_raw(r.width, r.height, bytes).context("Invalid X11 capture")
        })?;
        self.check()?;
        Ok(frame)
    }
}
