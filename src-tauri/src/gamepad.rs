use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;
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

/// Returns the XInput button bitmask required to summon RecompHub to the foreground.
fn combo_mask(combo: &str) -> u16 {
    // XInput button bit flags:
    // DPAD: 0x0001..0x0008, START: 0x0010, BACK/SELECT/MINUS: 0x0020
    // LB: 0x0100, RB (R1): 0x0200, GUIDE (Home, via XInputGetStateEx): 0x0400
    match combo {
        "guide_rb" => 0x0400 | 0x0200,
        "back_start" => 0x0020 | 0x0010,
        "lb_rb_back" => 0x0100 | 0x0200 | 0x0020,
        "guide_start" => 0x0400 | 0x0010,
        _ => 0x0020 | 0x0200, // "back_rb" (default): Select/Back/Minus + RB (R1)
    }
}

#[cfg(target_os = "windows")]
mod win {
    use super::*;
    use core::ffi::c_void;

    const ERROR_SUCCESS: u32 = 0;
    const SW_RESTORE: i32 = 9;
    const SW_SHOW: i32 = 5;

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
                // Standard fallback (does not report Guide button, still supports Back+Start / LB+RB+Back)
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

        // Release always-on-top shortly after so normal window behavior resumes cleanly
        let win_clone = window.clone();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(180));
            let _ = win_clone.set_always_on_top(false);
        });
    }

    pub fn spawn_listener(
        app: AppHandle,
        config: Arc<Mutex<GamepadConfigState>>,
        shutdown: Arc<AtomicBool>,
    ) {
        std::thread::spawn(move || {
            let Some(get_state) = load_xinput_get_state() else {
                return;
            };

            let mut was_triggered = false;
            let mut held_ticks: u8 = 0;

            while !shutdown.load(Ordering::Relaxed) {
                let (enabled, mask) = {
                    let guard = config.lock().unwrap();
                    (guard.enabled, combo_mask(&guard.combo))
                };

                if !enabled {
                    was_triggered = false;
                    held_ticks = 0;
                    std::thread::sleep(Duration::from_millis(500));
                    continue;
                }

                let mut any_connected = false;
                let mut combo_down = false;

                for slot in 0..4u32 {
                    let mut state = XInputStateEx::default();
                    let res = unsafe { get_state(slot, &mut state) };
                    if res == ERROR_SUCCESS {
                        any_connected = true;
                        if (state.gamepad.w_buttons & mask) == mask {
                            combo_down = true;
                            break;
                        }
                    }
                }

                if combo_down {
                    if !was_triggered {
                        held_ticks = held_ticks.saturating_add(1);
                        // Require 2 consecutive polls (~120 ms) to avoid accidental glitches
                        if held_ticks >= 2 {
                            was_triggered = true;
                            force_bring_to_front(&app);
                            let _ = app.emit("gamepad-summon", ());
                        }
                    }
                } else {
                    was_triggered = false;
                    held_ticks = 0;
                }

                // Back off to 500 ms when no controller is connected (0.00% CPU usage)
                let sleep_ms = if any_connected { 60 } else { 500 };
                std::thread::sleep(Duration::from_millis(sleep_ms));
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

    static WAV_VARIANTS: OnceLock<Vec<Vec<u8>>> = OnceLock::new();
    static VARIANT_IDX: AtomicUsize = AtomicUsize::new(0);

    /// Synthesizes a soft, warm console-style UI tick (58 ms, 44.1 kHz mono 16-bit PCM WAV).
    fn build_tick_wav(start_freq: f32) -> Vec<u8> {
        const SAMPLE_RATE: u32 = 44_100;
        const DURATION_SECS: f32 = 0.042;
        let num_samples = (SAMPLE_RATE as f32 * DURATION_SECS) as usize;
        let data_bytes = (num_samples * 2) as u32;
        let file_size = 36 + data_bytes;

        let mut wav = Vec::with_capacity((44 + data_bytes) as usize);
        // RIFF / WAVE header
        wav.extend_from_slice(b"RIFF");
        wav.extend_from_slice(&file_size.to_le_bytes());
        wav.extend_from_slice(b"WAVE");
        wav.extend_from_slice(b"fmt ");
        wav.extend_from_slice(&16u32.to_le_bytes()); // PCM chunk size
        wav.extend_from_slice(&1u16.to_le_bytes()); // PCM format
        wav.extend_from_slice(&1u16.to_le_bytes()); // Mono
        wav.extend_from_slice(&SAMPLE_RATE.to_le_bytes());
        wav.extend_from_slice(&(SAMPLE_RATE * 2).to_le_bytes()); // Byte rate
        wav.extend_from_slice(&2u16.to_le_bytes()); // Block align
        wav.extend_from_slice(&16u16.to_le_bytes()); // Bits per sample
        wav.extend_from_slice(b"data");
        wav.extend_from_slice(&data_bytes.to_le_bytes());

        let mut phase = 0.0f32;
        let end_freq = start_freq * 0.72;
        let attack_samples = (SAMPLE_RATE as f32 * 0.005) as usize;
        let fade_out_samples = (SAMPLE_RATE as f32 * 0.006) as usize;

        for i in 0..num_samples {
            let t = i as f32 / SAMPLE_RATE as f32;
            let progress = i as f32 / num_samples as f32;
            let freq = start_freq + (end_freq - start_freq) * progress;
            phase += std::f32::consts::TAU * freq / SAMPLE_RATE as f32;

            // Smooth attack, soft exponential decay, click-free tail fade
            let attack = if i < attack_samples {
                0.5 - 0.5 * (std::f32::consts::PI * i as f32 / attack_samples as f32).cos()
            } else {
                1.0
            };
            let tail = if i >= num_samples.saturating_sub(fade_out_samples) {
                (num_samples - 1 - i) as f32 / fade_out_samples as f32
            } else {
                1.0
            };
            let env = attack * (-t * 68.0).exp() * tail;

            // Very subtle, soft warm tick (~-12 dB quieter)
            let sample = (phase.sin() * 0.95 + (phase * 2.0).sin() * 0.05) * env * 0.055;
            let pcm = (sample.clamp(-1.0, 1.0) * i16::MAX as f32) as i16;
            wav.extend_from_slice(&pcm.to_le_bytes());
        }

        wav
    }

    pub fn play_nav_tick() {
        let variants = WAV_VARIANTS.get_or_init(|| {
            vec![
                build_tick_wav(440.0),
                build_tick_wav(465.0),
                build_tick_wav(490.0),
            ]
        });
        let idx = VARIANT_IDX.fetch_add(1, Ordering::Relaxed) % variants.len();
        let bytes = &variants[idx];
        // Safe: WAV_VARIANTS lives in a static OnceLock for the entire process lifetime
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
