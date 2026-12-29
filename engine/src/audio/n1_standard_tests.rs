//! Der Neuaufbau nach Geräteverlust, nachgestellt am echten cpal-Weg.
//!
//! Kein Stream, kein Ton: nur Aktivierung und Mischformat.

use std::ffi::c_void;
use std::time::Duration;

use cpal::traits::{DeviceTrait, HostTrait};

#[link(name = "kernel32")]
unsafe extern "system" {
    fn TrySubmitThreadpoolCallback(
        rueckruf: unsafe extern "system" fn(*mut c_void, *mut c_void),
        kontext: *mut c_void,
        umgebung: *const c_void,
    ) -> i32;
}

/// Was cpals Monitor-Rückruf auf dem Faden von Windows tut: STA anmelden und nie freigeben. Das Halten zwingt den
/// Pool, mehrere Fäden anzulegen — jeder davon bleibt STA.
unsafe extern "system" fn vergifte(_instanz: *mut c_void, _kontext: *mut c_void) {
    // SAFETY: CoInitializeEx auf dem eigenen Faden, ohne Zeiger; das Ergebnis ist hier gleichgültig.
    let _ = unsafe {
        windows::Win32::System::Com::CoInitializeEx(
            None,
            windows::Win32::System::Com::COINIT_APARTMENTTHREADED,
        )
    };
    std::thread::sleep(Duration::from_millis(150));
}

fn ist_threadmodus(text: &str) -> bool {
    text.contains("2147417850") || text.to_ascii_lowercase().contains("80010106")
}

#[test]
#[ignore = "braucht ein Ausgabegerät und vergiftet den Threadpool dieses Prozesses - einzeln mit --ignored --exact"]
fn vergifteter_pool_trifft_den_virtuellen_standard_nicht_den_konkreten() {
    let host = cpal::default_host();
    let Some(vorher) = host.default_output_device() else {
        eprintln!("kein Ausgabegerät - nichts nachzustellen");
        return;
    };
    assert!(
        vorher.default_output_config().is_ok(),
        "vorher: der virtuelle Standard öffnet"
    );
    let konkret = super::konkreter_standard(&host, host.default_output_device().unwrap());
    assert!(
        konkret.default_output_config().is_ok(),
        "vorher: der konkrete Standard öffnet"
    );

    for _ in 0..64 {
        // SAFETY: Rückruf mit passender Signatur, ohne Kontext und ohne eigene Umgebung (Standardpool).
        let ok = unsafe {
            TrySubmitThreadpoolCallback(vergifte, std::ptr::null_mut(), std::ptr::null())
        };
        assert_ne!(ok, 0, "TrySubmitThreadpoolCallback");
    }
    std::thread::sleep(Duration::from_millis(1200));

    let virtuell = host.default_output_device().unwrap();
    let fehler = virtuell
        .default_output_config()
        .expect_err("nachher: der virtuelle Standard muss am vergifteten Pool scheitern");
    let text = format!("{fehler}");
    eprintln!("virtueller Standard nach der Vergiftung: {text}");
    assert!(
        ist_threadmodus(&text),
        "erwartet RPC_E_CHANGED_MODE, kam: {text}"
    );

    // Der konkrete Endpunkt öffnet trotz vergiftetem Pool.
    let konkret = super::konkreter_standard(&host, host.default_output_device().unwrap());
    let ergebnis = konkret.default_output_config();
    eprintln!("konkreter Standard nach der Vergiftung: {ergebnis:?}");
    assert!(ergebnis.is_ok(), "nachher: der konkrete Standard öffnet");
}
