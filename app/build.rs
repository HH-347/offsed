//! Packs texts, and gives the program its icon, its version and the new look of dialogs
//! on Windows.

const MANIFEST: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<assembly xmlns="urn:schemas-microsoft-com:asm.v1" manifestVersion="1.0">
  <dependency>
    <dependentAssembly>
      <assemblyIdentity type="win32" name="Microsoft.Windows.Common-Controls" version="6.0.0.0" processorArchitecture="*" publicKeyToken="6595b64144ccf1df" language="*"/>
    </dependentAssembly>
  </dependency>
  <trustInfo xmlns="urn:schemas-microsoft-com:asm.v3">
    <security>
      <requestedPrivileges>
        <requestedExecutionLevel level="asInvoker" uiAccess="false"/>
      </requestedPrivileges>
    </security>
  </trustInfo>
  <compatibility xmlns="urn:schemas-microsoft-com:compatibility.v1">
    <application>
      <supportedOS Id="{8e0f7a12-bfb3-4fe8-b9a5-48fd50a15a9a}"/>
    </application>
  </compatibility>
  <application xmlns="urn:schemas-microsoft-com:asm.v3">
    <windowsSettings>
      <dpiAware xmlns="http://schemas.microsoft.com/SMI/2005/WindowsSettings">true/pm</dpiAware>
      <dpiAwareness xmlns="http://schemas.microsoft.com/SMI/2016/WindowsSettings">PerMonitorV2, PerMonitor</dpiAwareness>
      <longPathAware xmlns="http://schemas.microsoft.com/SMI/2016/WindowsSettings">true</longPathAware>
    </windowsSettings>
  </application>
</assembly>
"#;

/// Texts that are only needed now and then are packed.
fn pack(from: &str) {
    println!("cargo:rerun-if-changed={from}");
    let name = from.rsplit('/').next().unwrap();
    let to = std::path::Path::new(&std::env::var_os("OUT_DIR").unwrap()).join(name);
    let text = std::fs::read(from).unwrap();
    std::fs::write(to, miniz_oxide::deflate::compress_to_vec(&text, 10)).unwrap();
}

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    pack("notices.txt");
    pack("src/sheet/functions.txt");
    println!("cargo:rerun-if-changed=icon.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let mut about = winresource::WindowsResource::new();
    about.set_icon("icon.ico").set_manifest(MANIFEST);
    for (name, value) in [("ProductName", "offsed"), ("FileDescription", "offsed"), ("OriginalFilename", "offsed.exe"), ("LegalCopyright", "MIT License"), ("Comments", "Word, Excel and PowerPoint files without Office")] {
        about.set(name, value);
    }
    about.compile().expect("the icon and version for Windows");
}
