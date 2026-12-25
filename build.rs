//! Linker settings and resources for the Windows executable.

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=assets/golideck.ico");
    if std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc") {
        // Resolve the DLLs the exe imports from System32 only, never from the folder
        // the exe sits in: a DLL with the same name planted next to it (in Downloads,
        // say) would otherwise be loaded and run.
        println!("cargo:rustc-link-arg-bins=/DEPENDENTLOADFLAG:0x800");
        // Only the settings window uses OpenGL and UI Automation: keep them out of the dock.
        // The delay-load helper would search the exe folder first: main() rules that out
        // with SetDefaultDllDirectories.
        println!("cargo:rustc-link-arg-bins=/DELAYLOAD:opengl32.dll");
        println!("cargo:rustc-link-arg-bins=/DELAYLOAD:uiautomationcore.dll");
        // Only the widgets for the load of the PC and for the brightness use these.
        println!("cargo:rustc-link-arg-bins=/DELAYLOAD:pdh.dll");
        println!("cargo:rustc-link-arg-bins=/DELAYLOAD:dxva2.dll");
        println!("cargo:rustc-link-arg-bins=delayimp.lib");
        // The test build has no OpenGL imports to delay.
        println!("cargo:rustc-link-arg-bins=/IGNORE:4199");

        // The program icon, as a compiled resource file that link.exe takes directly
        // (no resource compiler needed).
        let ico = std::fs::read("assets/golideck.ico").expect("assets/golideck.ico");
        let res = std::path::Path::new(&std::env::var("OUT_DIR").unwrap()).join("golideck.res");
        std::fs::write(&res, ico_to_res(&ico)).expect("write golideck.res");
        println!("cargo:rustc-link-arg-bins={}", res.display());
    }
}

const RT_ICON: u16 = 3;
const RT_GROUP_ICON: u16 = 14;

/// Converts an .ico file into a .res file: one RT_ICON per image and icon group 1,
/// which Explorer shows as the exe's icon.
fn ico_to_res(ico: &[u8]) -> Vec<u8> {
    let u16_at = |i: usize| u16::from_le_bytes([ico[i], ico[i + 1]]);
    let u32_at = |i: usize| u32::from_le_bytes([ico[i], ico[i + 1], ico[i + 2], ico[i + 3]]);
    assert!(ico.len() >= 6 && u16_at(2) == 1, "not an .ico file");
    let count = u16_at(4) as usize;

    let mut res = Vec::new();
    // A .res file starts with an empty entry.
    push_resource(&mut res, 0, 0, 0, &[]);
    // GRPICONDIR: reserved, type (1 = icon), count; then one 14-byte entry per image.
    let mut group = Vec::new();
    group.extend(0u16.to_le_bytes());
    group.extend(1u16.to_le_bytes());
    group.extend((count as u16).to_le_bytes());
    for i in 0..count {
        let entry = 6 + i * 16;
        let size = u32_at(entry + 8) as usize;
        let offset = u32_at(entry + 12) as usize;
        let id = (i + 1) as u16;
        push_resource(&mut res, RT_ICON, id, 0x1010, &ico[offset..offset + size]);
        // Width, height, colors, reserved, planes, bit count, size: as in the .ico entry.
        group.extend_from_slice(&ico[entry..entry + 12]);
        group.extend(id.to_le_bytes());
    }
    push_resource(&mut res, RT_GROUP_ICON, 1, 0x1030, &group);
    res
}

/// Appends one resource (numeric type and name, neutral language) to a .res file.
fn push_resource(res: &mut Vec<u8>, kind: u16, id: u16, flags: u16, data: &[u8]) {
    res.extend((data.len() as u32).to_le_bytes()); // DataSize
    res.extend(32u32.to_le_bytes()); // HeaderSize
    res.extend([0xFF, 0xFF]);
    res.extend(kind.to_le_bytes()); // TYPE
    res.extend([0xFF, 0xFF]);
    res.extend(id.to_le_bytes()); // NAME
    res.extend(0u32.to_le_bytes()); // DataVersion
    res.extend(flags.to_le_bytes()); // MemoryFlags
    res.extend(0u16.to_le_bytes()); // LanguageId (neutral)
    res.extend(0u32.to_le_bytes()); // Version
    res.extend(0u32.to_le_bytes()); // Characteristics
    res.extend_from_slice(data);
    while !res.len().is_multiple_of(4) {
        res.push(0);
    }
}
