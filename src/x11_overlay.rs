//! A dedicated X connection owns all overlay resources. No input events, grabs or focus requests.
//! SHAPE Input is empty before the first map. A separate bounding mask clips out every empty
//! pixel, even on a server without a compositing manager or when the compositor restarts.
pub(crate) mod replies;

use anyhow::{Context, Result, anyhow, ensure};
use tiny_skia::Pixmap;
use tokio::sync::mpsc;
use x11rb::{
    connection::Connection,
    protocol::{
        shape::{ConnectionExt as _, SK, SO},
        xproto::{
            AtomEnum, ChangeWindowAttributesAux, ClipOrdering, ColormapAlloc, ConfigureWindowAux,
            ConnectionExt as _, CreateGCAux, CreateWindowAux, ImageFormat, ImageOrder, PropMode,
            Setup, StackMode, VisualClass, WindowClass,
        },
    },
    rust_connection::RustConnection,
    wrapper::ConnectionExt as _,
};

use crate::{
    ink::Ink,
    protocol,
    renderer::{Applied, Request},
};

const PUT_IMAGE_HEADER: usize = 24;

#[derive(Clone, Copy)]
struct Layout {
    width: u16,
    height: u16,
    color_stride: usize,
    mask_stride: usize,
    max_payload: usize,
}

impl Layout {
    fn new((w, h): (u32, u32), request_words: u16) -> Result<Self> {
        ensure!(
            (1..=i16::MAX as u32).contains(&w)
                && (1..=i16::MAX as u32).contains(&h)
                && u64::from(w) * u64::from(h) <= 64 * 1024 * 1024,
            "Invalid X11 overlay size {w}x{h}"
        );
        let color_stride = w as usize * 4;
        let max_payload = (usize::from(request_words) * 4).saturating_sub(PUT_IMAGE_HEADER);
        ensure!(
            max_payload >= color_stride,
            "X11 request limit is smaller than a scanline"
        );
        Ok(Self {
            width: w as u16,
            height: h as u16,
            color_stride,
            mask_stride: (w as usize).div_ceil(32) * 4,
            max_payload,
        })
    }

    // tiny-skia produces premultiplied RGBA. Xorg's common TrueColor layout is B,G,R,A
    // with a 1-bit, least-significant-bit-first bounding bitmap padded to 32 bits per row.
    fn prepare(self, pixels: &mut [u8], mask: &mut [u8], alpha: bool) -> Result<bool> {
        ensure!(
            pixels.len() == self.color_stride * usize::from(self.height)
                && mask.len() == self.mask_stride * usize::from(self.height),
            "Invalid X11 overlay buffer length"
        );
        mask.fill(0);
        let mut visible = false;
        for (row, bits) in pixels
            .chunks_exact_mut(self.color_stride)
            .zip(mask.chunks_exact_mut(self.mask_stride))
        {
            for (x, px) in row.as_chunks_mut::<4>().0.iter_mut().enumerate() {
                let a = px[3];
                if a == 0 || (!alpha && a < 96) {
                    continue;
                }
                visible = true;
                bits[x / 8] |= 1 << (x % 8);
                px.swap(0, 2);
                if !alpha && a != 255 {
                    for v in &mut px[..3] {
                        *v = ((u16::from(*v) * 255 + u16::from(a) / 2) / u16::from(a)).min(255)
                            as u8;
                    }
                    px[3] = 255;
                }
            }
        }
        Ok(visible)
    }
}

struct Plane {
    pixmap: u32,
    gc: u32,
    depth: u8,
    stride: usize,
}

impl Plane {
    fn new(
        c: &impl Connection,
        root: u32,
        layout: Layout,
        depth: u8,
        stride: usize,
    ) -> Result<Self> {
        let pixmap = c.generate_id()?;
        c.create_pixmap(depth, pixmap, root, layout.width, layout.height)?
            .check()?;
        let gc = c.generate_id()?;
        c.create_gc(gc, pixmap, &CreateGCAux::new())?.check()?;
        Ok(Self {
            pixmap,
            gc,
            depth,
            stride,
        })
    }

    fn upload(&self, c: &impl Connection, layout: Layout, bytes: &[u8]) -> Result<()> {
        // Do not depend on BIG-REQUESTS. Batch the checks into one round trip per plane.
        let rows = layout.max_payload / self.stride;
        let mut sent = Vec::new();
        for (i, block) in bytes.chunks(rows * self.stride).enumerate() {
            sent.push(c.put_image(
                ImageFormat::Z_PIXMAP,
                self.pixmap,
                self.gc,
                layout.width,
                (block.len() / self.stride) as u16,
                0,
                (i * rows) as i16,
                0,
                self.depth,
                block,
            )?);
        }
        c.sync()?;
        for request in sent {
            request.check()?;
        }
        Ok(())
    }
}

fn choose_visual(setup: &Setup, screen: usize, composited: bool) -> Result<(u8, u32)> {
    let root = setup.roots.get(screen).context("Missing X11 screen")?;
    let format = |depth, bpp| {
        setup
            .pixmap_formats
            .iter()
            .any(|f| f.depth == depth && f.bits_per_pixel == bpp && f.scanline_pad == 32)
    };
    ensure!(
        setup.image_byte_order == ImageOrder::LSB_FIRST
            && setup.bitmap_format_bit_order == ImageOrder::LSB_FIRST
            && format(1, 1),
        "Unsupported X11 bitmap layout"
    );
    let preferred = if composited { [32, 24] } else { [24, 32] };
    for depth in preferred {
        if let Some(v) = root
            .allowed_depths
            .iter()
            .filter(|d| d.depth == depth && format(depth, 32))
            .flat_map(|d| &d.visuals)
            .find(|v| {
                v.class == VisualClass::TRUE_COLOR
                    && (v.red_mask, v.green_mask, v.blue_mask) == (0xff0000, 0xff00, 0xff)
            })
        {
            return Ok((depth, v.visual_id));
        }
    }
    anyhow::bail!("X11 requires a 24- or 32-bit TrueColor visual")
}

pub(crate) struct X11Overlay<C: Connection = RustConnection> {
    conn: C,
    window: u32,
    layout: Layout,
    color: Plane,
    shape: Plane,
    mask: Vec<u8>,
    alpha: bool,
    mapped: bool,
    desktop: Option<std::sync::Arc<crate::backend::x11::Desktop>>,
    replies: Option<Box<replies::Replies>>,
}

impl X11Overlay {
    pub(crate) fn open(offset: (i32, i32), size: (u32, u32)) -> Result<Self> {
        let (conn, screen) = RustConnection::connect(None).context("Cannot open X11 display")?;
        Self::with_connection(conn, screen, offset, size)
    }
}

impl<C: Connection> X11Overlay<C> {
    fn with_connection(
        conn: C,
        screen: usize,
        offset: (i32, i32),
        size: (u32, u32),
    ) -> Result<Self> {
        let setup = conn.setup();
        let root = setup.roots.get(screen).context("Missing X11 screen")?.root;
        let layout = Layout::new(size, setup.maximum_request_length)?;
        let x = i16::try_from(offset.0).context("X11 monitor x offset out of range")?;
        let y = i16::try_from(offset.1).context("X11 monitor y offset out of range")?;
        let shape_version = conn
            .shape_query_version()
            .context("X11 SHAPE unavailable")?
            .reply()?;
        ensure!(
            (shape_version.major_version, shape_version.minor_version) >= (1, 1),
            "Click-through requires X11 SHAPE 1.1"
        );
        let cm = conn
            .intern_atom(true, format!("_NET_WM_CM_S{screen}").as_bytes())?
            .reply()?
            .atom;
        let composited = cm != 0 && conn.get_selection_owner(cm)?.reply()?.owner != 0;
        let (depth, visual) = choose_visual(setup, screen, composited)?;
        let cmap = conn.generate_id()?;
        conn.create_colormap(ColormapAlloc::NONE, cmap, root, visual)?
            .check()?;
        let window = conn.generate_id()?;
        let attrs = CreateWindowAux::new()
            .border_pixel(0)
            .background_pixel(0)
            .colormap(cmap)
            .override_redirect(1);
        conn.create_window(
            depth,
            window,
            root,
            x,
            y,
            layout.width,
            layout.height,
            0,
            WindowClass::INPUT_OUTPUT,
            visual,
            &attrs,
        )?
        .check()?;
        conn.shape_rectangles(
            SO::SET,
            SK::INPUT,
            ClipOrdering::UNSORTED,
            window,
            0,
            0,
            &[],
        )?
        .check()
        .context("Failed to make the X11 overlay click-through")?;
        ensure!(
            conn.shape_get_rectangles(window, SK::INPUT)?
                .reply()?
                .rectangles
                .is_empty(),
            "X11 server did not clear the overlay input region"
        );
        conn.change_property8(
            PropMode::REPLACE,
            window,
            AtomEnum::WM_NAME,
            AtomEnum::STRING,
            b"Freefall X11 overlay",
        )?
        .check()?;
        let color = Plane::new(&conn, root, layout, depth, layout.color_stride)?;
        let shape = Plane::new(&conn, root, layout, 1, layout.mask_stride)?;
        let mask = vec![0; layout.mask_stride * usize::from(layout.height)];
        Ok(Self {
            conn,
            window,
            layout,
            color,
            shape,
            mask,
            alpha: composited && depth == 32,
            mapped: false,
            desktop: None,
            replies: None,
        })
    }

    pub(crate) fn hide(&mut self) -> Result<()> {
        if self.mapped {
            self.conn.unmap_window(self.window)?.check()?;
            self.mapped = false;
        }
        Ok(())
    }

    // Consumes the pixel contents in place. Ink itself remains in video coordinates.
    pub(crate) fn present(&mut self, pixels: &mut [u8]) -> Result<()> {
        if !self.layout.prepare(pixels, &mut self.mask, self.alpha)? {
            return self.hide();
        }
        let c = &self.conn;
        self.color.upload(c, self.layout, pixels)?;
        self.shape.upload(c, self.layout, &self.mask)?;
        // The server retains the background on Expose, so no separate event pump is needed.
        c.change_window_attributes(
            self.window,
            &ChangeWindowAttributesAux::new().background_pixmap(self.color.pixmap),
        )?
        .check()?;
        c.shape_mask(SO::SET, SK::BOUNDING, self.window, 0, 0, self.shape.pixmap)?
            .check()?;
        c.configure_window(
            self.window,
            &ConfigureWindowAux::new().stack_mode(StackMode::ABOVE),
        )?
        .check()?;
        if !self.mapped {
            c.map_window(self.window)?.check()?;
            self.mapped = true;
        }
        c.clear_area(false, self.window, 0, 0, 0, 0)?.check()?;
        Ok(())
    }

    pub(crate) fn attach(
        &mut self,
        desktop: std::sync::Arc<crate::backend::x11::Desktop>,
        preferences: Option<tokio::sync::watch::Sender<replies::Preferences>>,
        mic: bool,
    ) {
        self.desktop = Some(desktop);
        self.replies = preferences.map(|prefs| Box::new(replies::Replies::new(prefs, mic)));
    }

    fn draw(&mut self, ink: &mut Ink, cmd: &serde_json::Value) -> Result<bool> {
        if let Some(desktop) = &self.desktop {
            desktop.check()?;
            if let Some(samples) = cmd.as_array() {
                for sample in samples {
                    ink.apply(sample)?;
                }
                if let Some(bubble) = &mut self.replies {
                    bubble.show(
                        &desktop.layout,
                        desktop.pointer()?,
                        "Drag the logo to move this reply.",
                        true,
                    )?;
                }
                return Ok(false);
            }
            if let Some(bubble) = &mut self.replies
                && crate::ink::is_reply(cmd)
            {
                if let Some(text) = ink.caption(cmd, &desktop.layout)? {
                    bubble.show(&desktop.layout, desktop.pointer()?, text, false)?;
                }
                return Ok(false);
            }
        }
        let cleared = ink.apply(cmd)?;
        if cleared && let Some(bubble) = &mut self.replies {
            bubble.clear();
        }
        Ok(cleared)
    }

    fn redraw(&mut self, ink: &Ink, visible: bool) -> Result<()> {
        if !visible || ink.is_empty() {
            return self.hide();
        }
        if let Some(desktop) = &self.desktop {
            desktop.check()?;
            let mut pixels = desktop.layout.paint(ink)?;
            desktop.check()?;
            return self.present(pixels.data_mut());
        }
        let width = u32::from(self.layout.width);
        let height = u32::from(self.layout.height);
        let mut pixels = Pixmap::new(width, height).context("Cannot allocate X11 ink buffer")?;
        ink.paint(&mut pixels, width as i32, height as i32)?;
        self.present(pixels.data_mut())
    }

    fn handle_request(&mut self, request: Request, ink: &mut Ink, visible: &mut bool) {
        match request {
            Request::Apply(cmd, reply) => {
                let result = self.draw(ink, &cmd).and_then(|cleared| {
                    if *visible {
                        self.redraw(ink, true)?;
                    }
                    Ok(Applied { cleared, step: 0 })
                });
                let _ = reply.send(result);
            }
            Request::Status(text, kind, reply) => {
                if let (Some(desktop), Some(bubble)) = (&self.desktop, &mut self.replies)
                    && !matches!(kind, crate::renderer::StatusKind::Message(_))
                {
                    let result = desktop.check().and_then(|_| {
                        bubble.safety(&desktop.layout, desktop.pointer()?, kind, text)
                    });
                    let _ = reply.send(result);
                    return;
                }
                ink.set_status(text, kind.tone());
                let result = if *visible {
                    self.redraw(ink, true)
                } else {
                    Ok(())
                };
                let _ = reply.send(result);
            }
            Request::Visible(next, reply) => {
                let result = if *visible == next {
                    Ok(())
                } else {
                    self.redraw(ink, next)
                };
                if result.is_ok() {
                    *visible = next;
                    if let Some(bubble) = &mut self.replies {
                        bubble.set_visible(next);
                    }
                }
                let _ = reply.send(result);
            }
            Request::Typewriter(_, reply) => {
                let _ = reply.send(Err(anyhow!(
                    "Typewriter animation requires a Wayland layer-shell overlay"
                )));
            }
            Request::Retarget(_, reply) => {
                let _ = reply.send(Err(anyhow!(
                    "Cannot move an X11 overlay to a Wayland output"
                )));
            }
            Request::Reset(reply) => {
                ink.reset();
                if let Some(bubble) = &mut self.replies {
                    bubble.clear();
                    bubble.set_visible(true);
                }
                *visible = true;
                let _ = reply.send(self.hide());
            }
            Request::Frame(reply) => {
                let _ = reply.send(Err(anyhow!("Use X11 screen capture for frames")));
            }
            Request::RawFrame(reply) => {
                let _ = reply.send(Err(anyhow!("Use X11 screen capture for frames")));
            }
        }
    }

    pub(crate) fn run(
        mut self,
        screen: protocol::Screen,
        mut requests: mpsc::Receiver<Request>,
        runtime: tokio::runtime::Handle,
    ) {
        let mut ink = Ink::new(screen.width, screen.height);
        let mut visible = true;
        loop {
            let active = visible && self.replies.as_ref().is_some_and(|b| b.active());
            if !active && !self.mapped {
                let Some(request) = requests.blocking_recv() else {
                    break;
                };
                self.handle_request(request, &mut ink, &mut visible);
                continue;
            }
            if let Some(desktop) = &self.desktop {
                if desktop.check().is_err() {
                    // Withdraw stale windows immediately. Leave the channel alive for
                    // the session's normal Reset acknowledgement during teardown.
                    ink.reset();
                    if let Some(bubble) = &mut self.replies {
                        bubble.clear();
                    }
                    if self.hide().is_err() {
                        break;
                    }
                    continue;
                }
                if active
                    && let Some(bubble) = &mut self.replies
                    && let Err(err) = bubble.tick(&desktop.layout)
                {
                    eprintln!("[OVERLAY] Reply failed: {err:#}");
                    bubble.clear();
                }
            }
            // Service the small drag handle even between model messages.
            let interval = std::time::Duration::from_millis(if active { 25 } else { 200 });
            match runtime.block_on(async { tokio::time::timeout(interval, requests.recv()).await })
            {
                Ok(Some(request)) => self.handle_request(request, &mut ink, &mut visible),
                Ok(None) => break,
                Err(_) => continue,
            }
        }
    }
}

impl<C: Connection> Drop for X11Overlay<C> {
    fn drop(&mut self) {
        let _ = self.conn.destroy_window(self.window);
        let _ = self.conn.flush();
        // Closing this dedicated connection also frees the pixmaps, colormap and GCs.
    }
}

#[cfg(test)]
#[path = "x11_overlay/tests.rs"]
mod tests;
