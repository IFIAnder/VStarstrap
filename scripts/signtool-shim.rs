//! Minimal `signtool.exe` stand-in for the Tauri Windows bundler.
//!
//! Tauri's Windows bundler still shells out to `signtool verify /pa <path>` to
//! decide whether a binary is already signed, even when a custom signing
//! command is configured. This shim implements only that verification call,
//! answered through WinVerifyTrust. Signing itself is handled by
//! `scripts/sign-windows.ps1` via `bundle.windows.signCommand`.

use std::ffi::c_void;
use std::os::windows::ffi::OsStrExt;
use std::path::Path;

#[repr(C)]
struct Guid {
    data1: u32,
    data2: u16,
    data3: u16,
    data4: [u8; 8],
}

// WINTRUST_ACTION_GENERIC_VERIFY_V2
const WINTRUST_ACTION_GENERIC_VERIFY_V2: Guid = Guid {
    data1: 0x00AA_C56B,
    data2: 0xCD44,
    data3: 0x11D0,
    data4: [0x8C, 0xC2, 0x00, 0xC0, 0x4F, 0xC2, 0x95, 0xEE],
};

#[repr(C)]
struct WinTrustFileInfo {
    cb_struct: u32,
    file_path: *const u16,
    h_file: *mut c_void,
    known_subject: *mut Guid,
}

#[repr(C)]
struct WinTrustData {
    cb_struct: u32,
    policy_callback_data: *mut c_void,
    sip_client_data: *mut c_void,
    ui_choice: u32,
    revocation_checks: u32,
    union_choice: u32,
    file: *mut WinTrustFileInfo,
    state_action: u32,
    wvt_state_data: *mut c_void,
    url_reference: *mut u16,
    prov_flags: u32,
    ui_context: u32,
    signature_settings: *mut c_void,
}

const WTD_UI_NONE: u32 = 2;
const WTD_REVOKE_NONE: u32 = 0;
const WTD_CHOICE_FILE: u32 = 1;
const WTD_STATEACTION_VERIFY: u32 = 1;
const WTD_STATEACTION_CLOSE: u32 = 2;
const WTD_REVOCATION_CHECK_NONE: u32 = 0x10;
const WTD_CACHE_ONLY_URL_RETRIEVAL: u32 = 0x1000;

#[link(name = "wintrust")]
extern "system" {
    fn WinVerifyTrust(hwnd: *mut c_void, action_id: *const Guid, data: *mut c_void) -> i32;
}

fn verify(path: &Path) -> i32 {
    let wide: Vec<u16> = path.as_os_str().encode_wide().chain(Some(0)).collect();
    let mut file_info = WinTrustFileInfo {
        cb_struct: std::mem::size_of::<WinTrustFileInfo>() as u32,
        file_path: wide.as_ptr(),
        h_file: std::ptr::null_mut(),
        known_subject: std::ptr::null_mut(),
    };
    let mut data = WinTrustData {
        cb_struct: std::mem::size_of::<WinTrustData>() as u32,
        policy_callback_data: std::ptr::null_mut(),
        sip_client_data: std::ptr::null_mut(),
        ui_choice: WTD_UI_NONE,
        revocation_checks: WTD_REVOKE_NONE,
        union_choice: WTD_CHOICE_FILE,
        file: &mut file_info as *mut WinTrustFileInfo,
        state_action: WTD_STATEACTION_VERIFY,
        wvt_state_data: std::ptr::null_mut(),
        url_reference: std::ptr::null_mut(),
        prov_flags: WTD_REVOCATION_CHECK_NONE | WTD_CACHE_ONLY_URL_RETRIEVAL,
        ui_context: 0,
        signature_settings: std::ptr::null_mut(),
    };
    let status = unsafe {
        WinVerifyTrust(
            std::ptr::null_mut(),
            &WINTRUST_ACTION_GENERIC_VERIFY_V2,
            &mut data as *mut WinTrustData as *mut c_void,
        )
    };
    data.state_action = WTD_STATEACTION_CLOSE;
    unsafe {
        WinVerifyTrust(
            std::ptr::null_mut(),
            &WINTRUST_ACTION_GENERIC_VERIFY_V2,
            &mut data as *mut WinTrustData as *mut c_void,
        );
    }
    status
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.len() < 3 {
        eprintln!("signtool-shim: usage: signtool verify /pa <file>");
        std::process::exit(2);
    }
    if args[1].eq_ignore_ascii_case("verify") {
        let target = &args[args.len() - 1];
        let path = Path::new(target);
        if !path.is_file() {
            eprintln!("signtool-shim: file not found: {target}");
            std::process::exit(2);
        }
        let status = verify(path);
        if status == 0 {
            println!("Successfully verified signature: {target}");
            std::process::exit(0);
        }
        eprintln!(
            "signtool-shim: signature verification failed for {target} (WinVerifyTrust 0x{:08X})",
            status as u32
        );
        std::process::exit(1);
    }
    eprintln!(
        "signtool-shim: unsupported command '{}'; signing is handled by bundle.windows.signCommand",
        args[1]
    );
    std::process::exit(2);
}
