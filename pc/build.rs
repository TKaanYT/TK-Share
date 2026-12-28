//! Compiles the shader, and the icon and version. windres cannot open paths with spaces or Turkish letters,
//! so it works on copies inside the build folder.
use std::ffi::{CStr, c_char, c_void};
use std::ptr::{null, null_mut};
use std::{env, fs, path::PathBuf, process::Command};

const RC: &str = r#"#pragma code_page(65001)
1 ICON "icon.ico"
1 VERSIONINFO
FILEVERSION 1,1,0,0
PRODUCTVERSION 1,1,0,0
BEGIN
  BLOCK "StringFileInfo"
  BEGIN
    BLOCK "041F04B0"
    BEGIN
      VALUE "ProductName", "TK Share"
      VALUE "FileDescription", "TK Share"
      VALUE "FileVersion", "1.1.0"
    END
  END
  BLOCK "VarFileInfo"
  BEGIN
    VALUE "Translation", 0x041F, 1200
  END
END
"#;

#[link(name = "d3dcompiler_47", kind = "raw-dylib")]
unsafe extern "system" {
    #[allow(clippy::too_many_arguments)]
    fn D3DCompile(source: *const u8, len: usize, name: *const u8, defines: *const c_void, include: *const c_void, entry: *const c_char,
        target: *const c_char, flags: u32, flags2: u32, code: *mut *mut Blob, errors: *mut *mut Blob) -> i32;
}
/// The start of the COM interface ID3DBlob.
#[repr(C)]
struct Blob { methods: *const BlobMethods }
#[repr(C)]
struct BlobMethods { unknown: [usize; 3], data: unsafe extern "system" fn(*mut Blob) -> *const u8, len: unsafe extern "system" fn(*mut Blob) -> usize }

fn shader(source: &str, entry: &CStr, target: &CStr) -> Vec<u8> {
    let (mut code, mut errors) = (null_mut(), null_mut());
    unsafe {
        let bytes = |b: *mut Blob| std::slice::from_raw_parts(((*(*b).methods).data)(b), ((*(*b).methods).len)(b)).to_vec();
        let r = D3DCompile(source.as_ptr(), source.len(), null(), null(), null(), entry.as_ptr(), target.as_ptr(), 1 << 15, 0, &mut code, &mut errors);
        assert!(r >= 0, "{}", if errors.is_null() { "shader".into() } else { String::from_utf8_lossy(&bytes(errors)).into_owned() });
        bytes(code)
    }
}

fn main() {
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    println!("cargo:rerun-if-changed=src/screen.hlsl");
    let hlsl = fs::read_to_string("src/screen.hlsl").unwrap();
    fs::write(out.join("vs.cso"), shader(&hlsl, c"vs", c"vs_4_0")).unwrap();
    fs::write(out.join("ps.cso"), shader(&hlsl, c"ps", c"ps_4_0")).unwrap();
    println!("cargo:rerun-if-changed=icon.ico");
    fs::copy("icon.ico", out.join("icon.ico")).unwrap();
    fs::write(out.join("app.rc"), RC).unwrap();
    let ok = Command::new("windres").args(["app.rc", "-O", "coff", "-o", "app.o"]).current_dir(&out).status().unwrap().success();
    assert!(ok, "windres failed");
    println!("cargo:rustc-link-arg-bins={}", out.join("app.o").display());
}
