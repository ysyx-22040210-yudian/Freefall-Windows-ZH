//! Persistent devices scoped to the selected Wayland connection.
#[cfg(not(target_os = "linux"))]
fn main() -> anyhow::Result<()> {
    anyhow::bail!("freefall-wayland is only supported on Linux Wayland");
}

#[cfg(target_os = "linux")]
fn main() -> anyhow::Result<std::process::ExitCode> {
    wayland::run()
}

#[cfg(target_os = "linux")]
mod wayland {
    use std::{
        collections::BTreeSet,
        io::{self, BufRead, Seek, Write},
        os::fd::AsFd,
        process::ExitCode,
        time::Instant,
    };

    use anyhow::{Result, ensure};
    use clap::Parser;
    use freefall::{WaylandOutputs, backend::OutputTransform};
    use serde::Deserialize;
    use wayland_client::{
        Connection, Dispatch, EventQueue, Proxy, QueueHandle, delegate_dispatch, delegate_noop,
        globals::{GlobalListContents, registry_queue_init},
        protocol::{
            wl_output::WlOutput,
            wl_pointer::{Axis, AxisSource, ButtonState},
            wl_registry,
            wl_seat::WlSeat,
        },
    };
    use wayland_protocols::xdg::xdg_output::zv1::client::{
        zxdg_output_manager_v1::ZxdgOutputManagerV1, zxdg_output_v1::ZxdgOutputV1,
    };
    use wayland_protocols_misc::zwp_virtual_keyboard_v1::client::{
        zwp_virtual_keyboard_manager_v1::ZwpVirtualKeyboardManagerV1,
        zwp_virtual_keyboard_v1::ZwpVirtualKeyboardV1,
    };
    use wayland_protocols_wlr::virtual_pointer::v1::client::{
        zwlr_virtual_pointer_manager_v1::ZwlrVirtualPointerManagerV1,
        zwlr_virtual_pointer_v1::ZwlrVirtualPointerV1,
    };

    // Keep Ctrl+Alt+Fn as function keys instead of requesting a console switch.
    const KEYMAP: &std::ffi::CStr = cr#"xkb_keymap {
    xkb_keycodes { include "evdev+aliases(qwerty)" };
    xkb_types { include "complete" };
    xkb_compatibility { include "complete" };
    xkb_symbols { include "pc+us+inet(evdev)+srvr_ctrl(no_srvr_keys)" };
};"#;

    #[derive(Default)]
    struct State {
        outputs: WaylandOutputs,
        target: PointerTarget,
    }
    impl AsMut<WaylandOutputs> for State {
        fn as_mut(&mut self) -> &mut WaylandOutputs {
            &mut self.outputs
        }
    }
    delegate_dispatch!(State: [WlOutput: usize] => WaylandOutputs);
    delegate_dispatch!(State: [ZxdgOutputV1: usize] => WaylandOutputs);
    delegate_noop!(State: ignore ZxdgOutputManagerV1);
    impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for State {
        fn event(
            state: &mut State,
            _: &wl_registry::WlRegistry,
            event: wl_registry::Event,
            _: &GlobalListContents,
            _: &Connection,
            _: &QueueHandle<State>,
        ) {
            state.target.registry_event(event);
        }
    }
    delegate_noop!(State: ignore WlSeat);
    delegate_noop!(State: ignore ZwpVirtualKeyboardManagerV1);
    delegate_noop!(State: ignore ZwpVirtualKeyboardV1);
    delegate_noop!(State: ignore ZwlrVirtualPointerManagerV1);
    delegate_noop!(State: ignore ZwlrVirtualPointerV1);

    #[derive(Deserialize)]
    #[serde(tag = "op", rename_all = "snake_case")]
    enum Input {
        Move {
            x: u32,
            y: u32,
            width: u32,
            height: u32,
            transform: OutputTransform,
        },
        Button {
            code: u32,
            down: bool,
        },
        Scroll {
            dx: i32,
            dy: i32,
        },
        Press {
            code: u32,
            mods: u32,
        },
        Key {
            code: u32,
            down: bool,
        },
        Modifiers {
            mods: u32,
        },
    }

    #[derive(Debug, Default, PartialEq, Eq)]
    enum PointerTarget {
        #[default]
        Desktop,
        Single(u32),
        Bound(u32),
        Invalid,
    }

    impl PointerTarget {
        fn named(version: u32, global: u32, output_count: usize) -> Result<Self> {
            if version >= 2 {
                return Ok(Self::Bound(global));
            }
            ensure!(
                output_count == 1,
                "Multiple outputs require virtual pointer protocol v2"
            );
            Ok(Self::Single(global))
        }

        fn registry_event(&mut self, event: wl_registry::Event) {
            match (&*self, event) {
                (Self::Single(id) | Self::Bound(id), wl_registry::Event::GlobalRemove { name })
                    if *id == name =>
                {
                    *self = Self::Invalid
                }
                (Self::Single(_), wl_registry::Event::Global { interface, .. })
                    if interface == "wl_output" =>
                {
                    *self = Self::Invalid
                }
                _ => {}
            }
        }

        fn check(&self) -> Result<()> {
            ensure!(
                *self != Self::Invalid,
                "Virtual pointer output removed or layout changed"
            );
            Ok(())
        }
    }

    // Invert Smithay's Transform::transform_point_in. Absolute coordinates include
    // the extent itself, so a reflected origin maps to width or height.
    fn inverse_transform(
        transform: OutputTransform,
        x: u32,
        y: u32,
        w: u32,
        h: u32,
    ) -> (u32, u32, u32, u32) {
        use OutputTransform::*;
        match transform {
            Normal => (x, y, w, h),
            Rotate90 => (y, w - x, h, w),
            Rotate180 => (w - x, h - y, w, h),
            Rotate270 => (h - y, x, h, w),
            Flipped => (w - x, y, w, h),
            Flipped90 => (y, x, h, w),
            Flipped180 => (x, h - y, w, h),
            Flipped270 => (h - y, w - x, h, w),
        }
    }

    #[derive(Parser)]
    struct Options {
        #[arg(long)]
        output: Option<String>,
    }

    pub(super) fn run() -> Result<ExitCode> {
        let options = Options::parse();
        let conn = Connection::connect_to_env()?;
        let (globals, mut queue) = registry_queue_init::<State>(&conn)?;
        let mut state = State::default();
        let q = queue.handle();
        let seat: WlSeat = globals.bind(&q, 1..=7, ())?;
        let pointer_manager: ZwlrVirtualPointerManagerV1 = globals.bind(&q, 1..=2, ())?;
        let key_manager: ZwpVirtualKeyboardManagerV1 = globals.bind(&q, 1..=1, ())?;
        let output = if let Some(name) = options.output {
            WaylandOutputs::discover(&globals, &mut queue, &mut state)?;
            let (output, global) = state.outputs.named(&name)?;
            // A removal can arrive during discovery, before we know the target ID.
            state.target = globals.contents().with_list(|list| {
                let outputs = list.iter().filter(|g| g.interface == "wl_output");
                ensure!(
                    outputs.clone().any(|g| g.name == global),
                    "Output {name} disappeared during discovery"
                );
                PointerTarget::named(pointer_manager.version(), global, outputs.count())
            })?;
            matches!(state.target, PointerTarget::Bound(_)).then_some(output)
        } else {
            None
        };
        let mut map = tempfile::tempfile()?;
        let source = KEYMAP.to_bytes_with_nul();
        map.write_all(source)?;
        map.rewind()?;
        let pointer = if let Some(output) = output {
            pointer_manager.create_virtual_pointer_with_output(Some(&seat), Some(output), &q, ())
        } else {
            pointer_manager.create_virtual_pointer(Some(&seat), &q, ())
        };
        let keyboard = key_manager.create_virtual_keyboard(&seat, &q, ());
        keyboard.keymap(1, map.as_fd(), source.len() as u32);
        Devices {
            pointer,
            keyboard,
            queue,
            state,
            epoch: Instant::now(),
            held_buttons: BTreeSet::new(),
            held_keys: BTreeSet::new(),
            held_modifiers: 0,
        }
        .serve(io::stdin().lock(), io::stdout().lock())
    }

    struct Devices {
        pointer: ZwlrVirtualPointerV1,
        keyboard: ZwpVirtualKeyboardV1,
        queue: EventQueue<State>,
        state: State,
        epoch: Instant,
        held_buttons: BTreeSet<u32>,
        held_keys: BTreeSet<u32>,
        held_modifiers: u32,
    }

    impl Devices {
        fn serve(mut self, input: impl BufRead, output: impl Write) -> Result<ExitCode> {
            let result = self.commands(input, output);
            let cleanup = self.release_all();
            self.keyboard.destroy();
            self.pointer.destroy();
            let flushed = self.queue.flush();
            cleanup?;
            flushed?;
            if let Err(error) = result {
                eprintln!("[INPUT] {error:#}");
                return Ok(ExitCode::from(2));
            }
            Ok(ExitCode::SUCCESS)
        }

        fn release_all(&mut self) -> Result<()> {
            let time = self.epoch.elapsed().as_millis() as u32;
            if !self.held_buttons.is_empty() {
                for &code in &self.held_buttons {
                    self.pointer.button(time, code, ButtonState::Released);
                }
                self.pointer.frame();
            }
            for &code in &self.held_keys {
                self.keyboard.key(time, code, 0);
            }
            self.keyboard.modifiers(0, 0, 0, 0);
            if let Err(e) = self.queue.roundtrip(&mut self.state) {
                self.queue.flush()?;
                return Err(e.into());
            }
            Ok(())
        }

        fn commands(&mut self, input: impl BufRead, mut output: impl Write) -> Result<()> {
            self.queue.roundtrip(&mut self.state)?;
            self.state.target.check()?;
            writeln!(output, "ready")?;
            output.flush()?;
            for line in input.lines() {
                let input = serde_json::from_str(&line?)?;
                let targeted = self.state.target != PointerTarget::Desktop
                    && matches!(
                        input,
                        Input::Move { .. }
                            | Input::Button { down: true, .. }
                            | Input::Scroll { .. }
                    );
                if targeted {
                    // Pick up removals that arrived while blocked on stdin.
                    self.queue.roundtrip(&mut self.state)?;
                    self.state.target.check()?;
                }
                self.apply(input)?;
                self.queue.roundtrip(&mut self.state)?;
                if targeted {
                    self.state.target.check()?;
                }
                writeln!(output, "ok")?;
                output.flush()?;
            }
            Ok(())
        }

        fn apply(&mut self, input: Input) -> Result<()> {
            let time = self.epoch.elapsed().as_millis() as u32;
            let pointer = &self.pointer;
            let keyboard = &self.keyboard;
            match input {
                Input::Move {
                    x,
                    y,
                    width,
                    height,
                    transform,
                } => {
                    ensure!(x < width && y < height, "position outside output");
                    let (x, y, width, height) =
                        if matches!(self.state.target, PointerTarget::Bound(_)) {
                            inverse_transform(transform, x, y, width, height)
                        } else {
                            (x, y, width, height)
                        };
                    pointer.motion_absolute(time, x, y, width, height);
                    pointer.frame();
                }
                Input::Button { code, down } => {
                    ensure!((272..=274).contains(&code), "unsupported pointer button");
                    if self.held_buttons.contains(&code) == down {
                        return Ok(());
                    }
                    pointer.button(
                        time,
                        code,
                        if down {
                            ButtonState::Pressed
                        } else {
                            ButtonState::Released
                        },
                    );
                    pointer.frame();
                    if down {
                        self.held_buttons.insert(code);
                    } else {
                        self.held_buttons.remove(&code);
                    }
                }
                Input::Scroll { dx, dy } => {
                    if dx == 0 && dy == 0 {
                        return Ok(());
                    }
                    for (axis, steps) in [(Axis::VerticalScroll, dy), (Axis::HorizontalScroll, dx)]
                    {
                        if steps != 0 {
                            pointer.axis_discrete(time, axis, f64::from(steps) * 15.0, steps);
                        }
                    }
                    // Niri only attaches the source to an already started axis frame.
                    pointer.axis_source(AxisSource::Wheel);
                    pointer.frame();
                }
                Input::Key { code, down } => {
                    if self.held_keys.contains(&code) == down {
                        return Ok(());
                    }
                    keyboard.key(time, code, u32::from(down));
                    if down {
                        self.held_keys.insert(code);
                    } else {
                        self.held_keys.remove(&code);
                    }
                }
                Input::Press { code, mods } => {
                    // Re-pressing a held key must leave it down.
                    let held = self.held_keys.contains(&code);
                    keyboard.modifiers(self.held_modifiers | mods, 0, 0, 0);
                    keyboard.key(time, code, u32::from(!held));
                    keyboard.key(time, code, u32::from(held));
                    keyboard.modifiers(self.held_modifiers, 0, 0, 0);
                }
                Input::Modifiers { mods } => {
                    self.held_modifiers = mods;
                    keyboard.modifiers(mods, 0, 0, 0);
                }
            }
            Ok(())
        }
    }

    #[cfg(test)]
    mod wire {
        use super::*;
        use std::{io::Read, os::unix::net::UnixStream, thread};

        const DOWN: &str = r#"{"op":"button","code":272,"down":true}"#;
        const UP: &str = r#"{"op":"button","code":272,"down":false}"#;
        const CTRL: &str = r#"{"op":"modifiers","mods":4}"#;
        const W_DOWN: &str = r#"{"op":"key","code":17,"down":true}"#;
        const W_UP: &str = r#"{"op":"key","code":17,"down":false}"#;

        #[derive(Clone, Copy, PartialEq)]
        enum Fault {
            None,
            RemoveOn(&'static str),
            BrokenPipe,
        }

        // A private Wayland peer only needs registry binds and sync replies to
        // exercise real proxy requests, including their order relative to destroy.
        fn exercise(lines: &[&str], fault: Fault) -> Result<(ExitCode, Vec<String>)> {
            let (client, mut server) = UnixStream::pair()?;
            let (output, reader) = UnixStream::pair()?;
            let peer = thread::spawn(move || -> Result<Vec<String>> {
                let mut requests = Vec::new();
                let mut registry = 0;
                let mut bindings = Vec::new();
                let mut reader = Some(reader);
                let mut incoming = server.try_clone()?;
                let mut word = || -> io::Result<u32> {
                    let mut buf = [0; 4];
                    incoming.read_exact(&mut buf)?;
                    Ok(u32::from_ne_bytes(buf))
                };
                loop {
                    let id = word()?;
                    let header = word()?;
                    let opcode = (header & 0xffff) as usize;
                    let size = (header >> 16) / 4;
                    let args = (2..size).map(|_| word()).collect::<io::Result<Vec<_>>>()?;
                    if id == 1 {
                        if opcode == 1 {
                            registry = args[0];
                        } else {
                            // wl_callback.done
                            server.write_all(
                                &[args[0], 12 << 16, 0].map(u32::to_ne_bytes).concat(),
                            )?;
                        }
                    } else if id == registry {
                        bindings.push(*args.last().unwrap());
                    } else {
                        let interface = if id == bindings[0] {
                            ZwlrVirtualPointerV1::interface()
                        } else {
                            assert_eq!(id, bindings[1]);
                            ZwpVirtualKeyboardV1::interface()
                        };
                        let name = interface.requests[opcode].name;
                        if fault == Fault::RemoveOn(name) {
                            // wl_registry.global_remove
                            server.write_all(
                                &[registry, (12 << 16) | 1, 7].map(u32::to_ne_bytes).concat(),
                            )?;
                        }
                        if fault == Fault::BrokenPipe && name == "button" {
                            drop(reader.take());
                        }
                        requests.push(match name {
                            "button" | "key" => format!("{name} {} {}", args[1], args[2]),
                            "modifiers" => format!("mods {}", args[0]),
                            "axis_source" => format!("source {}", args[0]),
                            "axis_discrete" => format!("axis {} {}", args[1], args[3] as i32),
                            _ => name.to_owned(),
                        });
                        if name == "destroy" && id == bindings[0] {
                            return Ok(requests);
                        }
                    }
                }
            });
            let conn = Connection::from_socket(client)?;
            let (globals, queue) = registry_queue_init::<State>(&conn)?;
            let q = queue.handle();
            let devices = Devices {
                pointer: globals.registry().bind(1, 2, &q, ()),
                keyboard: globals.registry().bind(2, 1, &q, ()),
                queue,
                state: State {
                    target: PointerTarget::Bound(7),
                    ..State::default()
                },
                epoch: Instant::now(),
                held_buttons: BTreeSet::new(),
                held_keys: BTreeSet::new(),
                held_modifiers: 0,
            };
            let result = devices.serve(lines.join("\n").as_bytes(), output);
            drop(conn);
            Ok((result?, peer.join().unwrap()?))
        }

        #[test]
        fn every_exit_releases_the_press_before_destroy() -> Result<()> {
            for (last, fault) in [
                ("", Fault::None),
                ("{", Fault::None),
                (r#"{"op":"button","code":0,"down":true}"#, Fault::None),
                ("", Fault::RemoveOn("button")),
                ("", Fault::BrokenPipe),
            ] {
                let (result, requests) = exercise(&[CTRL, W_DOWN, DOWN, last], fault)?;
                let expected = if last.is_empty() && fault == Fault::None {
                    ExitCode::SUCCESS
                } else {
                    ExitCode::from(2)
                };
                assert_eq!(result, expected);
                assert_eq!(
                    requests,
                    [
                        "mods 4",
                        "key 17 1",
                        "button 272 1",
                        "frame",
                        "button 272 0",
                        "frame",
                        "key 17 0",
                        "mods 0",
                        "destroy",
                        "destroy"
                    ]
                );
            }
            Ok(())
        }

        #[test]
        fn repeated_key_edges_are_idempotent() -> Result<()> {
            let (result, requests) = exercise(&[W_DOWN, W_DOWN, W_UP, W_UP, CTRL], Fault::None)?;
            assert_eq!(result, ExitCode::SUCCESS);
            assert_eq!(
                requests,
                [
                    "key 17 1", "key 17 0", "mods 4", "mods 0", "destroy", "destroy"
                ]
            );
            Ok(())
        }

        #[test]
        fn pressing_a_held_key_keeps_it_down_until_release() -> Result<()> {
            let (result, requests) = exercise(
                &[W_DOWN, r#"{"op":"press","code":17,"mods":1}"#, W_UP, CTRL],
                Fault::None,
            )?;
            assert_eq!(result, ExitCode::SUCCESS);
            assert_eq!(
                requests,
                [
                    "key 17 1", "mods 1", "key 17 0", "key 17 1", "mods 0", "key 17 0", "mods 4",
                    "mods 0", "destroy", "destroy"
                ]
            );
            Ok(())
        }

        #[test]
        fn releases_and_keyboard_survive_output_removal() -> Result<()> {
            let (result, requests) = exercise(
                &[
                    DOWN,
                    DOWN,
                    CTRL,
                    UP,
                    UP,
                    r#"{"op":"press","code":38,"mods":0}"#,
                    CTRL,
                ],
                Fault::RemoveOn("modifiers"),
            )?;
            assert_eq!(result, ExitCode::SUCCESS);
            assert_eq!(
                requests,
                [
                    "button 272 1",
                    "frame",
                    "mods 4",
                    "button 272 0",
                    "frame",
                    "mods 4",
                    "key 38 1",
                    "key 38 0",
                    "mods 4",
                    "mods 4",
                    "mods 0",
                    "destroy",
                    "destroy"
                ]
            );
            Ok(())
        }

        #[test]
        fn wheel_source_follows_nonempty_axes_only() -> Result<()> {
            let (result, requests) = exercise(
                &[
                    r#"{"op":"scroll","dx":0,"dy":0}"#,
                    r#"{"op":"scroll","dx":-1,"dy":2}"#,
                ],
                Fault::None,
            )?;
            assert_eq!(result, ExitCode::SUCCESS);
            assert_eq!(
                requests,
                [
                    "axis 0 2",
                    "axis 1 -1",
                    "source 0",
                    "frame",
                    "mods 0",
                    "destroy",
                    "destroy"
                ]
            );
            Ok(())
        }
    }

    #[test]
    fn named_pointer_requires_v2_for_multiple_outputs() -> Result<()> {
        assert_eq!(PointerTarget::named(1, 7, 1)?, PointerTarget::Single(7));
        assert!(PointerTarget::named(1, 7, 2).is_err());
        assert_eq!(PointerTarget::named(2, 7, 2)?, PointerTarget::Bound(7));
        Ok(())
    }

    #[test]
    fn output_removal_invalidates_only_its_pointer() -> Result<()> {
        for mut target in [PointerTarget::Single(7), PointerTarget::Bound(7)] {
            target.registry_event(wl_registry::Event::GlobalRemove { name: 8 });
            target.check()?;
            target.registry_event(wl_registry::Event::GlobalRemove { name: 7 });
            assert!(target.check().is_err());
        }
        let mut single = PointerTarget::Single(7);
        single.registry_event(wl_registry::Event::Global {
            name: 8,
            interface: "wl_output".into(),
            version: 4,
        });
        assert!(single.check().is_err());
        Ok(())
    }

    #[test]
    fn niri_pointer_inverts_logical_coordinates_and_extents() -> Result<()> {
        for (name, top_left, bottom_right) in [
            ("Normal", (3, 5, 120, 80), (113, 69, 120, 80)),
            ("90", (5, 117, 80, 120), (69, 7, 80, 120)),
            ("180", (117, 75, 120, 80), (7, 11, 120, 80)),
            ("270", (75, 3, 80, 120), (11, 113, 80, 120)),
            ("Flipped", (117, 5, 120, 80), (7, 69, 120, 80)),
            ("Flipped90", (5, 3, 80, 120), (69, 113, 80, 120)),
            ("Flipped180", (3, 75, 120, 80), (113, 11, 120, 80)),
            ("Flipped270", (75, 117, 80, 120), (11, 7, 80, 120)),
        ] {
            let transform = serde_json::from_value(serde_json::json!(name))?;
            assert_eq!(
                inverse_transform(transform, 3, 5, 120, 80),
                top_left,
                "{name}"
            );
            assert_eq!(
                inverse_transform(transform, 113, 69, 120, 80),
                bottom_right,
                "{name}"
            );
        }
        assert_eq!(
            inverse_transform(OutputTransform::Rotate180, 0, 0, 120, 80),
            (120, 80, 120, 80)
        );
        Ok(())
    }

    #[test]
    fn ctrl_alt_super_preserves_function_keys() {
        use xkbcommon::xkb;

        let context = xkb::Context::new(xkb::CONTEXT_NO_FLAGS);
        let map = xkb::Keymap::new_from_string(
            &context,
            KEYMAP.to_str().unwrap().to_owned(),
            xkb::KEYMAP_FORMAT_TEXT_V1,
            xkb::KEYMAP_COMPILE_NO_FLAGS,
        )
        .unwrap();
        let mut state = xkb::State::new(&map);
        state.update_mask(4 | 8 | 64, 0, 0, 0, 0, 0);
        for (n, code) in (59..=68u32).chain([87, 88]).enumerate() {
            let sym = state.key_get_one_sym(xkb::Keycode::new(code + 8));
            assert_eq!(xkb::keysym_get_name(sym), format!("F{}", n + 1));
        }
    }
}
