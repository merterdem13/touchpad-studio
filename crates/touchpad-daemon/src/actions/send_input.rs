use touchpad_core::config::VideoSeekMode;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYBD_EVENT_FLAGS, KEYEVENTF_KEYUP,
    VIRTUAL_KEY, VK_J, VK_L, VK_LEFT, VK_LWIN, VK_CONTROL, VK_RIGHT,
};

fn key_event(vk: u16, up: bool) -> INPUT {
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: VIRTUAL_KEY(vk),
                wScan: 0,
                dwFlags: if up {
                    KEYEVENTF_KEYUP
                } else {
                    KEYBD_EVENT_FLAGS(0)
                },
                time: 0,
                dwExtraInfo: 0,
            },
        },
    }
}

pub fn send_key_chord(vks: &[u16]) {
    if vks.is_empty() {
        return;
    }
    let mut inputs = Vec::with_capacity(vks.len() * 2);
    for &vk in vks {
        inputs.push(key_event(vk, false));
    }
    for &vk in vks.iter().rev() {
        inputs.push(key_event(vk, true));
    }
    unsafe {
        let _ = SendInput(&inputs, std::mem::size_of::<INPUT>() as i32);
    }
}

pub fn send_video_seek(delta: i8, mode: VideoSeekMode) {
    if delta == 0 {
        return;
    }
    let vk = match (mode, delta > 0) {
        (VideoSeekMode::Arrows, true) => VK_RIGHT.0,
        (VideoSeekMode::Arrows, false) => VK_LEFT.0,
        (VideoSeekMode::JL, true) => VK_L.0,
        (VideoSeekMode::JL, false) => VK_J.0,
    };
    let repeats = delta.unsigned_abs().min(5);
    for _ in 0..repeats {
        send_key_chord(&[vk]);
    }
}

pub fn send_virtual_desktop_switch(delta: i8) {
    if delta == 0 {
        return;
    }
    let arrow = if delta > 0 { VK_RIGHT.0 } else { VK_LEFT.0 };
    send_key_chord(&[VK_CONTROL.0, VK_LWIN.0, arrow]);
}
