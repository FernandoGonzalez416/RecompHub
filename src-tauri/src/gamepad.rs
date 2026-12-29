use serde::Serialize;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter, Manager};

#[derive(Debug, Clone)]
pub struct GamepadConfigState {
    pub enabled: bool,
    pub combo: String,
}

impl Default for GamepadConfigState {
    fn default() -> Self {
        Self {
            enabled: true,
            combo: "back_rb".to_string(),
        }
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GamepadInputEvent {
    pub kind: &'static str,  // "dir" | "btn"
    pub value: &'static str, // "up" | "down" | "left" | "right" | "a" | "b" | "x" | "y" | "lb" | "rb" | "start"
}

#[derive(Default, Debug, Clone, Copy)]
struct UnifiedPadState {
    dir: Option<&'static str>,
    a: bool,
    b: bool,
    x: bool,
    y: bool,
    lb: bool,
    rb: bool,
    back: bool,
    start: bool,
    guide: bool,
}

impl UnifiedPadState {
    fn combo_pressed(&self, combo: &str) -> bool {
        match combo {
            "guide_rb" => self.guide && self.rb,
            "back_start" => self.back && self.start,
            "lb_rb_back" => self.lb && self.rb && self.back,
            "guide_start" => self.guide && self.start,
            _ => self.back && self.rb, // "back_rb" (default): Select/Back/Minus + RB (R1)
        }
    }
}

#[cfg(target_os = "windows")]
mod win {
    use super::*;
    use core::ffi::c_void;

    const ERROR_SUCCESS: u32 = 0;
    const JOY_RETURNALL: u32 = 0x0000_00FF;
    const JOY_POVCENTERED: u32 = 65_535;
    const SW_RESTORE: i32 = 9;
    const SW_SHOW: i32 = 5;
    const STICK_DEADZONE_XINPUT: i32 = 18_000;
    const STICK_DEADZONE_WINMM: i32 = 18_000;

    #[repr(C)]
    #[derive(Default, Clone, Copy)]
    struct XInputGamepad {
        w_buttons: u16,
        b_left_trigger: u8,
        b_right_trigger: u8,
        s_thumb_lx: i16,
        s_thumb_ly: i16,
        s_thumb_rx: i16,
        s_thumb_ry: i16,
    }

    /// Layout matches both `XINPUT_STATE` and the extended `XInputGetStateEx` struct
    /// (which appends an extra 4-byte reserved field after `Gamepad`).
    #[repr(C)]
    #[derive(Default, Clone, Copy)]
    struct XInputStateEx {
        dw_packet_number: u32,
        gamepad: XInputGamepad,
        dw_padding_reserved: u32,
    }

    #[repr(C)]
    #[derive(Default, Clone, Copy)]
    struct JoyInfoEx {
        dw_size: u32,
        dw_flags: u32,
        dw_xpos: u32,
        dw_ypos: u32,
        dw_zpos: u32,
        dw_rpos: u32,
        dw_upos: u32,
        dw_vpos: u32,
        dw_buttons: u32,
        dw_button_number: u32,
        dw_pov: u32,
        dw_reserved1: u32,
        dw_reserved2: u32,
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct JoyCapsW {
        w_mid: u16,
        w_pid: u16,
        sz_pname: [u16; 32],
        w_xmin: u32,
        w_xmax: u32,
        w_ymin: u32,
        w_ymax: u32,
        w_zmin: u32,
        w_zmax: u32,
        w_num_buttons: u32,
        w_period_min: u32,
        w_period_max: u32,
        w_rmin: u32,
        w_rmax: u32,
        w_umin: u32,
        w_umax: u32,
        w_vmin: u32,
        w_vmax: u32,
        w_caps: u32,
        w_max_axes: u32,
        w_num_axes: u32,
        w_max_buttons: u32,
        sz_reg_key: [u16; 32],
        sz_oem_vxd: [u16; 260],
    }

    impl Default for JoyCapsW {
        fn default() -> Self {
            unsafe { std::mem::zeroed() }
        }
    }

    #[derive(Clone, Copy)]
    enum HidLayout {
        NintendoSwitch, // VID 0x057E (Pro Controller / Joy-Con)
        Sony,           // VID 0x054C (DS4 / DualSense)
        Generic,
    }

    type XInputGetStateFn = unsafe extern "system" fn(u32, *mut XInputStateEx) -> u32;

    #[link(name = "kernel32")]
    extern "system" {
        fn LoadLibraryA(lp_lib_file_name: *const i8) -> isize;
        fn GetProcAddress(h_module: isize, lp_proc_name: *const i8) -> *const c_void;
        fn GetCurrentThreadId() -> u32;
    }

    #[link(name = "user32")]
    extern "system" {
        fn GetForegroundWindow() -> isize;
        fn GetWindowThreadProcessId(hwnd: isize, lpdw_process_id: *mut u32) -> u32;
        fn AttachThreadInput(id_attach: u32, id_attach_to: u32, f_attach: i32) -> i32;
        fn ShowWindow(hwnd: isize, n_cmd_show: i32) -> i32;
        fn SetForegroundWindow(hwnd: isize) -> i32;
        fn BringWindowToTop(hwnd: isize) -> i32;
    }

    #[link(name = "winmm")]
    extern "system" {
        fn joyGetPosEx(u_joy_id: u32, pji: *mut JoyInfoEx) -> u32;
        fn joyGetDevCapsW(u_joy_id: usize, pjc: *mut JoyCapsW, cbjc: u32) -> u32;
    }

    fn load_xinput_get_state() -> Option<XInputGetStateFn> {
        unsafe {
            for dll in [
                b"xinput1_4.dll\0".as_slice(),
                b"xinput1_3.dll\0".as_slice(),
                b"xinput9_1_0.dll\0".as_slice(),
            ] {
                let module = LoadLibraryA(dll.as_ptr() as *const i8);
                if module == 0 {
                    continue;
                }
                // Ordinal 100 = XInputGetStateEx (exposes the Guide/Home button bit 0x0400)
                let proc_ex = GetProcAddress(module, 100usize as *const i8);
                if !proc_ex.is_null() {
                    return Some(std::mem::transmute::<*const c_void, XInputGetStateFn>(
                        proc_ex,
                    ));
                }
                let proc_std = GetProcAddress(module, b"XInputGetState\0".as_ptr() as *const i8);
                if !proc_std.is_null() {
                    return Some(std::mem::transmute::<*const c_void, XInputGetStateFn>(
                        proc_std,
                    ));
                }
            }
        }
        None
    }

    fn detect_hid_layout(slot: u32) -> HidLayout {
        let mut caps = JoyCapsW::default();
        let res = unsafe {
            joyGetDevCapsW(slot as usize, &mut caps, std::mem::size_of::<JoyCapsW>() as u32)
        };
        if res != 0 {
            return HidLayout::Generic;
        }
        match caps.w_mid {
            0x057E => HidLayout::NintendoSwitch,
            0x054C => HidLayout::Sony,
            _ => HidLayout::Generic,
        }
    }

    fn xinput_to_unified(gp: &XInputGamepad) -> UnifiedPadState {
        let b = gp.w_buttons;
        let dir = if (b & 0x0001) != 0 {
            Some("up")
        } else if (b & 0x0002) != 0 {
            Some("down")
        } else if (b & 0x0004) != 0 {
            Some("left")
        } else if (b & 0x0008) != 0 {
            Some("right")
        } else {
            let lx = gp.s_thumb_lx as i32;
            let ly = gp.s_thumb_ly as i32;
            if lx.abs() >= ly.abs() {
                if lx < -STICK_DEADZONE_XINPUT {
                    Some("left")
                } else if lx > STICK_DEADZONE_XINPUT {
                    Some("right")
                } else {
                    None
                }
            } else if ly > STICK_DEADZONE_XINPUT {
                Some("up")
            } else if ly < -STICK_DEADZONE_XINPUT {
                Some("down")
            } else {
                None
            }
        };

        UnifiedPadState {
            dir,
            a: (b & 0x1000) != 0,
            b: (b & 0x2000) != 0,
            x: (b & 0x4000) != 0,
            y: (b & 0x8000) != 0,
            lb: (b & 0x0100) != 0,
            rb: (b & 0x0200) != 0,
            back: (b & 0x0020) != 0,
            start: (b & 0x0010) != 0,
            guide: (b & 0x0400) != 0,
        }
    }

    fn winmm_to_unified(info: &JoyInfoEx, layout: HidLayout) -> UnifiedPadState {
        let b = info.dw_buttons;
        let pov = info.dw_pov;
        let dir = if pov != JOY_POVCENTERED && pov <= 36_000 {
            if pov >= 31_500 || pov <= 4_500 {
                Some("up")
            } else if pov > 4_500 && pov < 13_500 {
                Some("right")
            } else if pov >= 13_500 && pov <= 22_500 {
                Some("down")
            } else {
                Some("left")
            }
        } else {
            let dx = info.dw_xpos as i32 - 32_767;
            let dy = info.dw_ypos as i32 - 32_767;
            if dx.abs() >= dy.abs() {
                if dx < -STICK_DEADZONE_WINMM {
                    Some("left")
                } else if dx > STICK_DEADZONE_WINMM {
                    Some("right")
                } else {
                    None
                }
            } else if dy < -STICK_DEADZONE_WINMM {
                Some("up")
            } else if dy > STICK_DEADZONE_WINMM {
                Some("down")
            } else {
                None
            }
        };

        let (a, b_btn, x, y) = match layout {
            HidLayout::NintendoSwitch => (
                (b & 0x0002) != 0, // Switch A (right)
                (b & 0x0001) != 0, // Switch B (bottom)
                (b & 0x0008) != 0, // Switch X (top)
                (b & 0x0004) != 0, // Switch Y (left)
            ),
            HidLayout::Sony => (
                (b & 0x0002) != 0, // Cross
                (b & 0x0004) != 0, // Circle
                (b & 0x0001) != 0, // Square
                (b & 0x0008) != 0, // Triangle
            ),
            HidLayout::Generic => (
                (b & 0x0001) != 0,
                (b & 0x0002) != 0,
                (b & 0x0004) != 0,
                (b & 0x0008) != 0,
            ),
        };

        UnifiedPadState {
            dir,
            a,
            b: b_btn,
            x,
            y,
            lb: (b & 0x0010) != 0,
            rb: (b & 0x0020) != 0,
            back: (b & 0x0100) != 0,
            start: (b & 0x0200) != 0,
            guide: (b & 0x1000) != 0,
        }
    }

    fn is_main_window_foreground(app: &AppHandle) -> bool {
        let Some(window) = app.get_webview_window("main") else {
            return false;
        };
        let Ok(hwnd_val) = window.hwnd() else {
            return false;
        };
        let fg = unsafe { GetForegroundWindow() };
        fg != 0 && fg == hwnd_val.0 as isize
    }

    /// Reliably restores and brings RecompHub's window to the foreground, even over borderless/fullscreen games.
    fn force_bring_to_front(app: &AppHandle) {
        let Some(window) = app.get_webview_window("main") else {
            return;
        };

        let is_min = window.is_minimized().unwrap_or(false);
        let _ = window.show();
        if is_min {
            let _ = window.unminimize();
        }
        let _ = window.set_always_on_top(true);
        let _ = window.set_focus();

        if let Ok(hwnd_val) = window.hwnd() {
            let hwnd = hwnd_val.0 as isize;
            unsafe {
                ShowWindow(hwnd, if is_min { SW_RESTORE } else { SW_SHOW });
                let fg_hwnd = GetForegroundWindow();
                let mut dummy_pid: u32 = 0;
                let fg_thread = if fg_hwnd != 0 {
                    GetWindowThreadProcessId(fg_hwnd, &mut dummy_pid)
                } else {
                    0
                };
                let cur_thread = GetCurrentThreadId();
                let attached = if fg_thread != 0 && fg_thread != cur_thread {
                    AttachThreadInput(cur_thread, fg_thread, 1) != 0
                } else {
                    false
                };
                BringWindowToTop(hwnd);
                SetForegroundWindow(hwnd);
                if attached {
                    AttachThreadInput(cur_thread, fg_thread, 0);
                }
            }
        }

        let win_clone = window.clone();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(180));
            let _ = win_clone.set_always_on_top(false);
        });
    }

    /// Reads the active controller, preferring XInput when connected (Xbox / Steam Input / BetterJoy)
    /// and seamlessly falling back to WinMM HID for Switch Pro Controller, DualSense/DS4, and generic pads.
    fn read_active_pad(
        get_xinput: Option<XInputGetStateFn>,
        hid_layouts: &mut [Option<HidLayout>; 4],
    ) -> Option<UnifiedPadState> {
        if let Some(get_state) = get_xinput {
            for slot in 0..4u32 {
                let mut state = XInputStateEx::default();
                if unsafe { get_state(slot, &mut state) } == ERROR_SUCCESS {
                    return Some(xinput_to_unified(&state.gamepad));
                }
            }
        }

        for slot in 0..4u32 {
            let mut info = JoyInfoEx {
                dw_size: std::mem::size_of::<JoyInfoEx>() as u32,
                dw_flags: JOY_RETURNALL,
                ..Default::default()
            };
            if unsafe { joyGetPosEx(slot, &mut info) } == ERROR_SUCCESS {
                let layout = *hid_layouts[slot as usize]
                    .get_or_insert_with(|| detect_hid_layout(slot));
                return Some(winmm_to_unified(&info, layout));
            } else {
                hid_layouts[slot as usize] = None;
            }
        }

        None
    }

    fn emit_btn(app: &AppHandle, value: &'static str) {
        let _ = app.emit("gamepad-input", GamepadInputEvent { kind: "btn", value });
    }

    fn emit_dir(app: &AppHandle, value: &'static str) {
        let _ = app.emit("gamepad-input", GamepadInputEvent { kind: "dir", value });
    }

    pub fn spawn_listener(
        app: AppHandle,
        config: Arc<Mutex<GamepadConfigState>>,
        shutdown: Arc<AtomicBool>,
    ) {
        std::thread::spawn(move || {
            let get_xinput = load_xinput_get_state();
            let mut hid_layouts: [Option<HidLayout>; 4] = [None; 4];

            let mut was_combo_triggered = false;
            let mut combo_held_ticks: u8 = 0;
            let mut prev = UnifiedPadState::default();
            let mut last_dir: Option<&'static str> = None;
            let mut next_repeat_at = Instant::now();
            let mut suppress_ui_until = Instant::now();

            while !shutdown.load(Ordering::Relaxed) {
                let (enabled, combo_name) = {
                    let guard = config.lock().unwrap();
                    (guard.enabled, guard.combo.clone())
                };

                if !enabled {
                    was_combo_triggered = false;
                    combo_held_ticks = 0;
                    last_dir = None;
                    prev = UnifiedPadState::default();
                    std::thread::sleep(Duration::from_millis(500));
                    continue;
                }

                let Some(pad) = read_active_pad(get_xinput, &mut hid_layouts) else {
                    was_combo_triggered = false;
                    combo_held_ticks = 0;
                    last_dir = None;
                    prev = UnifiedPadState::default();
                    std::thread::sleep(Duration::from_millis(500));
                    continue;
                };

                let now = Instant::now();
                let combo_down = pad.combo_pressed(&combo_name);

                // 1. Global return shortcut (works from inside fullscreen/borderless games)
                if combo_down {
                    if !was_combo_triggered {
                        combo_held_ticks = combo_held_ticks.saturating_add(1);
                        if combo_held_ticks >= 2 {
                            was_combo_triggered = true;
                            suppress_ui_until = now + Duration::from_millis(550);
                            last_dir = None;
                            prev = pad;
                            force_bring_to_front(&app);
                            let _ = app.emit("gamepad-summon", ());
                        }
                    }
                } else {
                    was_combo_triggered = false;
                    combo_held_ticks = 0;
                }

                // 2. Native UI navigation while RecompHub is the foreground window
                let is_fg = is_main_window_foreground(&app);
                if is_fg && now >= suppress_ui_until && !pad.back && !pad.guide && !combo_down {
                    if pad.a && !prev.a {
                        emit_btn(&app, "a");
                    }
                    if pad.b && !prev.b {
                        emit_btn(&app, "b");
                    }
                    if pad.x && !prev.x {
                        emit_btn(&app, "x");
                    }
                    if pad.y && !prev.y {
                        emit_btn(&app, "y");
                    }
                    if pad.lb && !prev.lb {
                        emit_btn(&app, "lb");
                    }
                    if pad.rb && !prev.rb {
                        emit_btn(&app, "rb");
                    }
                    if pad.start && !prev.start {
                        emit_btn(&app, "start");
                    }

                    if let Some(dir) = pad.dir {
                        if last_dir != Some(dir) {
                            emit_dir(&app, dir);
                            last_dir = Some(dir);
                            next_repeat_at = now + Duration::from_millis(320);
                        } else if now >= next_repeat_at {
                            emit_dir(&app, dir);
                            next_repeat_at = now + Duration::from_millis(105);
                        }
                    } else {
                        last_dir = None;
                    }
                } else {
                    last_dir = None;
                }

                prev = pad;

                // Crisp 25 ms polling when focused; light 60 ms polling when behind a game
                std::thread::sleep(Duration::from_millis(if is_fg { 25 } else { 60 }));
            }
        });
    }
}

#[cfg(not(target_os = "windows"))]
mod win {
    use super::*;
    pub fn spawn_listener(
        _app: AppHandle,
        _config: Arc<Mutex<GamepadConfigState>>,
        _shutdown: Arc<AtomicBool>,
    ) {
    }
}

#[cfg(target_os = "windows")]
mod sound {
    use super::*;

    const SND_ASYNC: u32 = 0x0001;
    const SND_NODEFAULT: u32 = 0x0002;
    const SND_MEMORY: u32 = 0x0004;

    #[link(name = "winmm")]
    extern "system" {
        fn PlaySoundW(psz_sound: *const u8, hmod: isize, fdw_sound: u32) -> i32;
    }

    static NAV_TICK_WAV: OnceLock<Vec<u8>> = OnceLock::new();

    /// Embedded Nintendo Switch menu cursor tick (trimmed to 26 ms, 44.1 kHz mono 16-bit PCM).
    const RAW_NAV_TICK_WAV: &[u8] = include_bytes!("../assets/nav_tick.wav");

    /// Very subtle feedback gain (~-23 dB, 7% amplitude) so the tick stays gentle and unobtrusive.
    const NAV_SOUND_VOLUME: f32 = 0.07;

    fn build_scaled_nav_wav(volume: f32) -> Vec<u8> {
        let mut wav = RAW_NAV_TICK_WAV.to_vec();
        // Canonical RIFF/WAVE PCM header produced by Python `wave` is 44 bytes.
        if wav.len() > 44 && &wav[0..4] == b"RIFF" && &wav[36..40] == b"data" {
            for chunk in wav[44..].chunks_exact_mut(2) {
                let sample = i16::from_le_bytes([chunk[0], chunk[1]]) as f32;
                let scaled = (sample * volume)
                    .round()
                    .clamp(i16::MIN as f32, i16::MAX as f32) as i16;
                chunk.copy_from_slice(&scaled.to_le_bytes());
            }
        }
        wav
    }

    pub fn play_nav_tick() {
        let bytes = NAV_TICK_WAV.get_or_init(|| build_scaled_nav_wav(NAV_SOUND_VOLUME));
        // Safe: NAV_TICK_WAV lives in a static OnceLock for the entire process lifetime
        unsafe {
            PlaySoundW(bytes.as_ptr(), 0, SND_MEMORY | SND_ASYNC | SND_NODEFAULT);
        }
    }
}

#[cfg(not(target_os = "windows"))]
mod sound {
    pub fn play_nav_tick() {}
}

pub fn play_nav_tick() {
    sound::play_nav_tick();
}

pub fn spawn_global_hotkey_listener(
    app: AppHandle,
    config: Arc<Mutex<GamepadConfigState>>,
    shutdown: Arc<AtomicBool>,
) {
    win::spawn_listener(app, config, shutdown);
}
