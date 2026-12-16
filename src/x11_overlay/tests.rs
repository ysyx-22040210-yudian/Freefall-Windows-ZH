//! Offline tests use x11rb's real encoding against an in-memory X server transcript.
//! No DISPLAY, input events, credentials, or network connections are required.
use super::*;
use std::{cell::RefCell, collections::VecDeque, io, rc::Rc};
use x11rb::{
    protocol::{shape, xproto::*},
    rust_connection::{PollMode, Stream},
    utils::RawFdContainer,
    x11_utils::Serialize,
};

#[test]
fn color_channels_mask_alignment_and_clearing() -> Result<()> {
    let layout = Layout::new((35, 2), 4096)?;
    assert_eq!(layout.mask_stride, 8);
    let mut pixels = vec![0; 280];
    pixels[0..4].copy_from_slice(&[12, 40, 88, 90]);
    pixels[136..140].copy_from_slice(&[80, 120, 50, 128]);
    pixels[168..172].copy_from_slice(&[1, 2, 3, 255]);
    let mut mask = [0xff; 16];
    let mut alpha_pixels = pixels.clone();
    assert!(layout.prepare(&mut alpha_pixels, &mut mask, true)?);
    assert_eq!(&alpha_pixels[..4], &[88, 40, 12, 90]);
    assert_eq!(mask, [1, 0, 0, 0, 4, 0, 0, 0, 128, 0, 0, 0, 0, 0, 0, 0]);
    assert!(layout.prepare(&mut pixels, &mut mask, false)?);
    assert_eq!(&pixels[136..140], &[100, 239, 159, 255]);
    assert_eq!(mask[0], 0);
    pixels.fill(0);
    assert!(!layout.prepare(&mut pixels, &mut mask, true)?);
    assert_eq!(mask, [0; 16]);
    Ok(())
}

#[test]
fn invalid_layouts_and_short_buffers_are_rejected() -> Result<()> {
    for size in [
        (0, 100),
        (100, 0),
        (32768, 1),
        (20000, 20000),
        (1, u32::MAX),
    ] {
        assert!(Layout::new(size, u16::MAX).is_err());
    }
    assert!(Layout::new((1920, 1080), 100).is_err());
    let layout = Layout::new((3840, 2160), u16::MAX)?;
    assert!(layout.prepare(&mut [], &mut [], true).is_err());
    Ok(())
}

const SHAPE: u8 = 130;

#[derive(Default)]
struct Server {
    handshake: bool,
    composited: bool,
    reject_input: bool,
    old_shape: bool,
    pending: Vec<u8>,
    replies: VecDeque<u8>,
    requests: Vec<Vec<u8>>,
}

fn setup_packet() -> Vec<u8> {
    let mut setup = Setup {
        status: 1,
        protocol_major_version: 11,
        maximum_request_length: 4096,
        resource_id_base: 0x200000,
        resource_id_mask: 0x1fffff,
        bitmap_format_scanline_pad: 32,
        bitmap_format_scanline_unit: 32,
        pixmap_formats: [1, 24, 32]
            .map(|depth| Format {
                depth,
                bits_per_pixel: if depth == 1 { 1 } else { 32 },
                scanline_pad: 32,
            })
            .to_vec(),
        roots: vec![Screen {
            root: 90,
            width_in_pixels: 1920,
            height_in_pixels: 1080,
            root_depth: 24,
            root_visual: 24,
            allowed_depths: [24, 32]
                .map(|depth| Depth {
                    depth,
                    visuals: vec![Visualtype {
                        visual_id: depth.into(),
                        class: VisualClass::TRUE_COLOR,
                        red_mask: 0xff0000,
                        green_mask: 0xff00,
                        blue_mask: 0xff,
                        ..Default::default()
                    }],
                })
                .to_vec(),
            ..Default::default()
        }],
        ..Default::default()
    };
    setup.length = (setup.serialize().len() / 4 - 2) as u16;
    setup.serialize()
}

impl Server {
    fn request(&mut self, data: Vec<u8>) {
        let mut reply = vec![0u8; 32];
        reply[0] = 1;
        self.requests.push(data);
        reply[2..4].copy_from_slice(&(self.requests.len() as u16).to_ne_bytes());
        let req = self.requests.last().unwrap();
        match (req[0], req[1]) {
            (QUERY_EXTENSION_REQUEST, _) => {
                if req[8..].starts_with(b"SHAPE") {
                    reply[8] = 1;
                    reply[9] = SHAPE;
                }
            }
            (SHAPE, shape::QUERY_VERSION_REQUEST) => {
                reply[8..10].copy_from_slice(&1u16.to_ne_bytes());
                reply[10..12].copy_from_slice(&u16::from(!self.old_shape).to_ne_bytes());
            }
            (SHAPE, shape::GET_RECTANGLES_REQUEST) => {
                if self.reject_input {
                    reply[4..8].copy_from_slice(&2u32.to_ne_bytes());
                    reply[8..12].copy_from_slice(&1u32.to_ne_bytes());
                    reply.extend_from_slice(&[0, 0, 0, 0, 10, 0, 10, 0]);
                }
            }
            (INTERN_ATOM_REQUEST, _) => reply[8..12].copy_from_slice(&70u32.to_ne_bytes()),
            (GET_SELECTION_OWNER_REQUEST, _) => {
                reply[8..12].copy_from_slice(&u32::from(self.composited).to_ne_bytes());
            }
            (GET_INPUT_FOCUS_REQUEST, _) => {}
            (SHAPE, shape::RECTANGLES_REQUEST | shape::MASK_REQUEST)
            | (
                CREATE_WINDOW_REQUEST
                | CHANGE_WINDOW_ATTRIBUTES_REQUEST
                | CREATE_PIXMAP_REQUEST
                | CREATE_GC_REQUEST
                | CREATE_COLORMAP_REQUEST
                | CHANGE_PROPERTY_REQUEST
                | CONFIGURE_WINDOW_REQUEST
                | MAP_WINDOW_REQUEST
                | UNMAP_WINDOW_REQUEST
                | PUT_IMAGE_REQUEST
                | CLEAR_AREA_REQUEST
                | DESTROY_WINDOW_REQUEST,
                _,
            ) => return,
            (op, minor) => panic!("Unexpected X11 request {op}/{minor}"),
        }
        self.replies.extend(reply);
    }
}

struct MemoryStream(Rc<RefCell<Server>>);
impl Stream for MemoryStream {
    fn poll(&self, mode: PollMode) -> io::Result<()> {
        assert!(
            mode.writable() || !self.0.borrow().replies.is_empty(),
            "Missing mock reply"
        );
        Ok(())
    }

    fn read(&self, dst: &mut [u8], _: &mut Vec<RawFdContainer>) -> io::Result<usize> {
        let mut server = self.0.borrow_mut();
        if server.replies.is_empty() {
            return Err(io::ErrorKind::WouldBlock.into());
        }
        io::Read::read(&mut server.replies, dst)
    }

    fn write(&self, src: &[u8], _: &mut Vec<RawFdContainer>) -> io::Result<usize> {
        let mut server = self.0.borrow_mut();
        server.pending.extend_from_slice(src);
        if !server.handshake && server.pending.len() >= 12 {
            server.pending.drain(..12);
            server.handshake = true;
            server.replies.extend(setup_packet());
        }
        while server.handshake && server.pending.len() >= 4 {
            let len = usize::from(u16::from_ne_bytes([server.pending[2], server.pending[3]])) * 4;
            assert!((4..=16384).contains(&len));
            if server.pending.len() < len {
                break;
            }
            let request = server.pending.drain(..len).collect();
            server.request(request);
        }
        Ok(src.len())
    }
}

fn connect(server: &Rc<RefCell<Server>>) -> Result<X11Overlay<RustConnection<MemoryStream>>> {
    let connection = RustConnection::connect_to_stream(MemoryStream(server.clone()), 0)?;
    X11Overlay::with_connection(connection, 0, (-1400, 23), (1400, 7))
}

#[test]
fn no_window_is_mapped_if_input_cannot_pass_through() {
    for (old_shape, reject_input) in [(true, false), (false, true)] {
        let server = Rc::new(RefCell::new(Server {
            old_shape,
            reject_input,
            ..Server::default()
        }));
        let err = connect(&server)
            .err()
            .expect("unsafe input shape was accepted");
        assert!(
            err.to_string()
                .contains(if old_shape { "1.1" } else { "input region" })
        );
        assert!(
            !server
                .borrow()
                .requests
                .iter()
                .any(|req| req[0] == MAP_WINDOW_REQUEST)
        );
    }
}

#[test]
fn click_through_before_mapping_tiled_upload_clear_redraw_and_close() -> Result<()> {
    for composited in [true, false] {
        let server = Rc::new(RefCell::new(Server {
            composited,
            ..Server::default()
        }));
        let mut overlay = connect(&server)?;
        let mut pixels = vec![0; 1400 * 7 * 4];
        overlay.present(&mut pixels)?;
        assert!(!overlay.mapped);
        pixels[..4].copy_from_slice(&[10, 20, 30, 255]);
        overlay.present(&mut pixels)?;
        assert!(overlay.mapped);
        pixels.fill(0);
        overlay.present(&mut pixels)?;
        assert!(!overlay.mapped);
        pixels[3] = 255;
        overlay.present(&mut pixels)?;
        overlay.hide()?;
        drop(overlay);

        let requests = &server.borrow().requests;
        let first = |op| requests.iter().position(|req| req[0] == op).unwrap();
        let count = |op| requests.iter().filter(|req| req[0] == op).count();
        let create = &requests[first(CREATE_WINDOW_REQUEST)];
        let depth = if composited { 32 } else { 24 };
        assert_eq!(create[1], depth);
        assert_eq!(&create[12..14], &(-1400i16).to_ne_bytes());
        assert_eq!(&create[14..16], &23i16.to_ne_bytes());
        let before_map = &requests[..first(MAP_WINDOW_REQUEST)];
        assert!(before_map.iter().any(|r| r[0] == SHAPE
            && r[1] == shape::RECTANGLES_REQUEST
            && r[4] == u8::from(SO::SET)
            && r[5] == u8::from(SK::INPUT)
            && r.len() == 16));
        assert!(before_map.iter().any(|r| r[0] == SHAPE
            && r[1] == shape::MASK_REQUEST
            && r[5] == u8::from(SK::BOUNDING)));
        let bands: Vec<_> = before_map
            .iter()
            .filter(|r| r[0] == PUT_IMAGE_REQUEST && r[21] == depth)
            .map(|r| {
                (
                    u16::from_ne_bytes([r[18], r[19]]),
                    u16::from_ne_bytes([r[14], r[15]]),
                )
            })
            .collect();
        assert_eq!(bands, [(0, 2), (2, 2), (4, 2), (6, 1)]);
        assert_eq!(
            &requests[first(PUT_IMAGE_REQUEST)][24..28],
            &[30, 20, 10, 255]
        );
        assert_eq!(count(MAP_WINDOW_REQUEST), 2);
        assert_eq!(count(UNMAP_WINDOW_REQUEST), 2);
        assert_eq!(count(DESTROY_WINDOW_REQUEST), 1);
    }
    Ok(())
}

#[test]
fn visibility_toggle_skips_hidden_work_restores_ink_and_resets_cleanly() -> Result<()> {
    use crate::ink::Tone;
    use serde_json::json;
    use tokio::sync::oneshot;

    let server = Rc::new(RefCell::new(Server {
        composited: true,
        ..Server::default()
    }));
    let mut overlay = connect(&server)?;
    let mut ink = Ink::new(1400, 7);
    let mut visible = true;

    let send_apply = |overlay: &mut X11Overlay<RustConnection<MemoryStream>>,
                      ink: &mut Ink,
                      visible: &mut bool,
                      cmd: serde_json::Value|
     -> Result<Applied> {
        let (tx, mut rx) = oneshot::channel();
        overlay.handle_request(Request::Apply(cmd, tx), ink, visible);
        rx.try_recv()?
    };
    let send_visible = |overlay: &mut X11Overlay<RustConnection<MemoryStream>>,
                        ink: &mut Ink,
                        visible: &mut bool,
                        next: bool|
     -> Result<()> {
        let (tx, mut rx) = oneshot::channel();
        overlay.handle_request(Request::Visible(next, tx), ink, visible);
        rx.try_recv()?
    };

    let pen = json!({"type":"computer.ink","tool":"pen","color":"cyan","size":4,"points":["10,3","40,3"]});
    let reply = json!({"type":"computer.ink","tool":"text1","color":"cyan","size":6,"points":["60,1"],"text":"hi"});
    let clear = json!({"type":"annotations.clear"});

    // Drawing while visible uploads and maps the window.
    assert!(!send_apply(&mut overlay, &mut ink, &mut visible, pen.clone())?.cleared);
    assert!(overlay.mapped);
    assert!(visible);

    // Repeating Visible(true) is a no-op with zero X11 traffic.
    let before_noop = server.borrow().requests.len();
    send_visible(&mut overlay, &mut ink, &mut visible, true)?;
    assert_eq!(server.borrow().requests.len(), before_noop);

    // Hiding unmaps the window while retaining ink.
    send_visible(&mut overlay, &mut ink, &mut visible, false)?;
    assert!(!overlay.mapped);
    assert!(!visible);

    // Repeating Visible(false) and receiving ink or status while hidden do zero X11 work.
    let hidden_requests = server.borrow().requests.len();
    send_visible(&mut overlay, &mut ink, &mut visible, false)?;
    assert!(!send_apply(&mut overlay, &mut ink, &mut visible, reply)?.cleared);
    let (tx, mut rx) = oneshot::channel();
    overlay.handle_request(
        Request::Status(
            "Hidden status".into(),
            crate::renderer::StatusKind::Message(Tone::Info),
            tx,
        ),
        &mut ink,
        &mut visible,
    );
    rx.try_recv()??;
    assert_eq!(server.borrow().requests.len(), hidden_requests);
    assert!(!overlay.mapped);

    // Showing again paints and maps all ink accumulated while hidden.
    send_visible(&mut overlay, &mut ink, &mut visible, true)?;
    assert!(overlay.mapped);
    assert!(visible);
    assert!(
        server.borrow().requests[hidden_requests..]
            .iter()
            .any(|r| r[0] == PUT_IMAGE_REQUEST)
    );
    assert!(
        server.borrow().requests[hidden_requests..]
            .iter()
            .any(|r| r[0] == MAP_WINDOW_REQUEST)
    );

    // Clearing while hidden does zero X11 work, and showing afterwards stays unmapped.
    send_visible(&mut overlay, &mut ink, &mut visible, false)?;
    assert!(!overlay.mapped);
    let cleared_requests = server.borrow().requests.len();
    assert!(send_apply(&mut overlay, &mut ink, &mut visible, clear)?.cleared);
    let (tx, mut rx) = oneshot::channel();
    overlay.handle_request(
        Request::Status(
            String::new(),
            crate::renderer::StatusKind::Message(Tone::Info),
            tx,
        ),
        &mut ink,
        &mut visible,
    );
    rx.try_recv()??;
    assert_eq!(server.borrow().requests.len(), cleared_requests);
    send_visible(&mut overlay, &mut ink, &mut visible, true)?;
    assert!(!overlay.mapped);
    assert_eq!(server.borrow().requests.len(), cleared_requests);

    // Resetting while hidden restores visible=true so the next session's ink renders.
    send_visible(&mut overlay, &mut ink, &mut visible, false)?;
    assert!(!visible);
    let (tx, mut rx) = oneshot::channel();
    overlay.handle_request(Request::Reset(tx), &mut ink, &mut visible);
    rx.try_recv()??;
    assert!(visible);
    assert!(!overlay.mapped);
    send_apply(&mut overlay, &mut ink, &mut visible, pen)?;
    assert!(overlay.mapped);

    // Retarget is rejected on X11.
    let (tx, mut rx) = oneshot::channel();
    overlay.handle_request(Request::Retarget("DP-1".into(), tx), &mut ink, &mut visible);
    assert!(rx.try_recv()?.is_err());

    Ok(())
}
