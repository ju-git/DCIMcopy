//! Repère un téléphone Android branché mais dont le transfert de fichiers est
//! désactivé : seule son interface de débogage (ADB) est alors visible.

use windows::Win32::Devices::DeviceAndDriverInstallation::*;
use windows::core::w;

pub fn adb_interface_present() -> bool {
    unsafe {
        let flags = DIGCF_PRESENT | DIGCF_ALLCLASSES;
        let Ok(set) = SetupDiGetClassDevsW(None, w!("USB"), None, flags) else {
            return false;
        };
        let mut found = false;
        let mut info = SP_DEVINFO_DATA {
            cbSize: size_of::<SP_DEVINFO_DATA>() as u32,
            ..Default::default()
        };
        let mut index = 0;
        while !found && SetupDiEnumDeviceInfo(set, index, &mut info).is_ok() {
            index += 1;
            let mut buf = [0u8; 2048];
            if SetupDiGetDeviceRegistryPropertyW(
                set, &info, SPDRP_COMPATIBLEIDS, None, Some(&mut buf), None,
            )
            .is_ok()
            {
                let wide: Vec<u16> =
                    buf.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
                found = String::from_utf16_lossy(&wide)
                    .to_ascii_lowercase()
                    .contains("class_ff&subclass_42&prot_01");
            }
        }
        let _ = SetupDiDestroyDeviceInfoList(set);
        found
    }
}
