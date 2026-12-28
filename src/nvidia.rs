//! Fortnite's profile in the NVIDIA driver, through NVIDIA's public NVAPI.
//! Layouts and ids come from github.com/NVIDIA/nvapi.
use crate::engine::Result;
use std::{ffi::c_void, mem::transmute, ptr::null_mut, sync::OnceLock};
use windows::{
    Win32::System::LibraryLoader::{GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW},
    core::{s, w},
};

pub const POWER_MODE: u32 = 0x1057_EB71;
pub const PRERENDER_LIMIT: u32 = 0x007B_A09E;
pub const VSYNC: u32 = 0x00A8_79CF;
pub const SHADER_CACHE_SIZE: u32 = 0x00AC_8497;
pub const TEXTURE_QUALITY: u32 = 0x00CE_2691;
pub const REFRESH_RATE: u32 = 0x0064_B541;
pub const ANISO_SAMPLES: u32 = 0x00E7_3211;
pub const ANISO_BILINEAR: u32 = 0x0084_CD70;
pub const SHADER_CACHE: u32 = 0x0019_8FFF;
pub const ANSEL: u32 = 0x1075_D972;
pub const AMBIENT_OCCLUSION: u32 = 0x0066_7329;
pub const FXAA: u32 = 0x1074_C972;
pub const MFAA: u32 = 0x0098_C1AC;
pub const FRAME_LIMIT: u32 = 0x1083_5002;
pub const WHISPER_MODE: u32 = 0x1011_5C8D;
pub const BATTERY_FPS: u32 = 0x1011_5C8C;
pub const IMAGE_SCALING: u32 = 0x1044_4444;

const NOT_FOUND: i32 = -160;
const NO_PRIVILEGE: i32 = -137;

type Text = [u16; 2048];
type Handle = *mut c_void;

#[repr(C, packed(4))]
struct Setting {
    version: u32,
    name: Text,
    id: u32,
    kind: u32,
    location: u32,
    is_predefined: u32,
    has_predefined: u32,
    predefined: [u32; 1025],
    current: [u32; 1025],
}

#[repr(C)]
struct Application {
    version: u32,
    predefined: u32,
    name: Text,
    friendly: Text,
    launcher: Text,
}

const fn version<T>(v: u32) -> u32 {
    size_of::<T>() as u32 | v << 16
}

/// Both structs are plain integers, so all-zero is a valid value.
fn zeroed<T>() -> Box<T> {
    unsafe { Box::<T>::new_zeroed().assume_init() }
}

struct Api {
    create: unsafe extern "C" fn(*mut Handle) -> i32,
    destroy: unsafe extern "C" fn(Handle) -> i32,
    load: unsafe extern "C" fn(Handle) -> i32,
    save: unsafe extern "C" fn(Handle) -> i32,
    find_app: unsafe extern "C" fn(Handle, *const u16, *mut Handle, *mut Application) -> i32,
    get: unsafe extern "C" fn(Handle, Handle, u32, *mut Setting) -> i32,
    set: unsafe extern "C" fn(Handle, Handle, *mut Setting) -> i32,
    reset: unsafe extern "C" fn(Handle, Handle, u32) -> i32,
    gpus: unsafe extern "C" fn(*mut Handle, *mut u32) -> i32,
    load_info: unsafe extern "C" fn(Handle, *mut LoadInfo) -> i32,
    thermal: unsafe extern "C" fn(Handle, u32, *mut Thermal) -> i32,
}

#[repr(C)]
#[derive(Default)]
struct LoadInfo {
    version: u32,
    flags: u32,
    /// (present, percent) for the 3D engine, memory controller, video engine and bus.
    domains: [[u32; 2]; 8],
}

#[repr(C)]
#[derive(Default)]
struct Thermal {
    version: u32,
    count: u32,
    /// controller, lowest, highest, current, target
    sensors: [[i32; 5]; 3],
}

/// Load in percent and temperature in °C of the first NVIDIA card.
pub fn live() -> Option<(f32, i32)> {
    let api = api()?;
    let (mut cards, mut count) = ([null_mut(); 64], 0);
    let mut load = LoadInfo { version: version::<LoadInfo>(1), ..Default::default() };
    let mut heat = Thermal { version: version::<Thermal>(2), ..Default::default() };
    unsafe {
        if (api.gpus)(cards.as_mut_ptr(), &mut count) != 0 || count == 0 || (api.load_info)(cards[0], &mut load) != 0 {
            return None;
        }
        let read = (api.thermal)(cards[0], 0, &mut heat) == 0;
        (load.domains[0][0] & 1 == 1).then_some((load.domains[0][1] as f32, if read { heat.sensors[0][3] } else { 0 }))
    }
}

fn api() -> Option<&'static Api> {
    static API: OnceLock<Option<Api>> = OnceLock::new();
    API.get_or_init(|| unsafe {
        let dll = LoadLibraryExW(w!("nvapi64.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32).ok()?;
        let query: unsafe extern "C" fn(u32) -> *const c_void = transmute(GetProcAddress(dll, s!("nvapi_QueryInterface"))?);
        let find = |id: u32| Some(query(id)).filter(|p| !p.is_null());
        let init: unsafe extern "C" fn() -> i32 = transmute(find(0x0150_e828)?);
        if init() != 0 {
            return None;
        }
        Some(Api {
            create: transmute::<*const c_void, unsafe extern "C" fn(*mut Handle) -> i32>(find(0x0694_d52e)?),
            destroy: transmute::<*const c_void, unsafe extern "C" fn(Handle) -> i32>(find(0xdad9_cff8)?),
            load: transmute::<*const c_void, unsafe extern "C" fn(Handle) -> i32>(find(0x375d_bd6b)?),
            save: transmute::<*const c_void, unsafe extern "C" fn(Handle) -> i32>(find(0xfcbc_7e14)?),
            find_app: transmute::<*const c_void, unsafe extern "C" fn(Handle, *const u16, *mut Handle, *mut Application) -> i32>(
                find(0xeee5_66b2)?,
            ),
            get: transmute::<*const c_void, unsafe extern "C" fn(Handle, Handle, u32, *mut Setting) -> i32>(find(0x73bf_8338)?),
            set: transmute::<*const c_void, unsafe extern "C" fn(Handle, Handle, *mut Setting) -> i32>(find(0x577d_d202)?),
            reset: transmute::<*const c_void, unsafe extern "C" fn(Handle, Handle, u32) -> i32>(find(0x53f0_381e)?),
            gpus: transmute::<*const c_void, unsafe extern "C" fn(*mut Handle, *mut u32) -> i32>(find(0xe5ac_921f)?),
            load_info: transmute::<*const c_void, unsafe extern "C" fn(Handle, *mut LoadInfo) -> i32>(find(0x60de_d2ed)?),
            thermal: transmute::<*const c_void, unsafe extern "C" fn(Handle, u32, *mut Thermal) -> i32>(find(0xe364_0a56)?),
        })
    })
    .as_ref()
}

fn check(code: i32, action: &str) -> Result<()> {
    match code {
        0 => Ok(()),
        NO_PRIVILEGE => Err(format!("The NVIDIA driver needs admin rights to {action}")),
        _ => Err(format!("The NVIDIA driver could not {action} (code {code})")),
    }
}

/// An open copy of the driver settings, positioned on Fortnite's profile.
pub struct Profile {
    api: &'static Api,
    session: Handle,
    profile: Handle,
}

impl Profile {
    pub fn open() -> Result<Self> {
        let api = api().ok_or("No NVIDIA driver found")?;
        let mut this = Self { api, session: null_mut(), profile: null_mut() };
        unsafe {
            check((api.create)(&mut this.session), "open its settings")?;
            check((api.load)(this.session), "load its settings")?;
            let mut name: Box<Text> = zeroed();
            for (slot, c) in name.iter_mut().zip(crate::sys::FORTNITE_EXE.to_lowercase().encode_utf16()) {
                *slot = c;
            }
            let mut app: Box<Application> = zeroed();
            app.version = version::<Application>(1);
            check((api.find_app)(this.session, name.as_ptr(), &mut this.profile, &mut *app), "find its Fortnite profile")?;
        }
        Ok(this)
    }

    /// The user's own value, or `None` while the driver default applies.
    pub fn get(&self, id: u32) -> Result<Option<u32>> {
        let mut s: Box<Setting> = zeroed();
        s.version = version::<Setting>(1);
        match unsafe { (self.api.get)(self.session, self.profile, id, &mut *s) } {
            NOT_FOUND => Ok(None),
            code => {
                check(code, "read a setting")?;
                // Location 0 is this profile. Anything else is inherited.
                let own = s.location == 0 && s.is_predefined == 0;
                Ok(own.then(|| s.current[0]))
            }
        }
    }

    pub fn set(&self, id: u32, value: Option<u32>) -> Result<()> {
        let Some(value) = value else {
            let code = unsafe { (self.api.reset)(self.session, self.profile, id) };
            return if code == NOT_FOUND { Ok(()) } else { check(code, "reset a setting") };
        };
        let mut s: Box<Setting> = zeroed();
        s.version = version::<Setting>(1);
        s.id = id;
        s.current[0] = value;
        check(unsafe { (self.api.set)(self.session, self.profile, &mut *s) }, "change a setting")
    }

    pub fn save(&self) -> Result<()> {
        check(unsafe { (self.api.save)(self.session) }, "save its settings")
    }
}

impl Drop for Profile {
    fn drop(&mut self) {
        if !self.session.is_null() {
            unsafe { (self.api.destroy)(self.session) };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layouts_match_the_nvidia_header() {
        assert_eq!(version::<Setting>(1), 0x13020);
        assert_eq!(version::<Application>(1), 0x13008);
        assert_eq!(std::mem::offset_of!(Setting, current), 8220);
    }

    #[test]
    #[ignore]
    fn real_live_readout() {
        let (load, temp) = live().unwrap();
        println!("load {load}%, {temp} C");
        assert!((0.0..=100.0).contains(&load) && (10..110).contains(&temp));
    }

    /// Real driver, in memory only: nothing is saved. Needs an NVIDIA card.
    #[test]
    #[ignore]
    fn real_driver_round_trip_without_saving() {
        let p = Profile::open().unwrap();
        for (name, id, value) in [
            ("power", POWER_MODE, 1), ("prerender", PRERENDER_LIMIT, 1), ("vsync", VSYNC, 0x0841_6747),
            ("cache", SHADER_CACHE_SIZE, u32::MAX), ("texture", TEXTURE_QUALITY, 0x14), ("refresh", REFRESH_RATE, 1), ("aniso", ANISO_SAMPLES, 1),
            ("bilinear", ANISO_BILINEAR, 1), ("cache-on", SHADER_CACHE, 1), ("ansel", ANSEL, 0), ("ao", AMBIENT_OCCLUSION, 0),
            ("fxaa", FXAA, 0), ("mfaa", MFAA, 0), ("limit", FRAME_LIMIT, 0), ("whisper", WHISPER_MODE, 0),
            ("battery", BATTERY_FPS, 0), ("scaling", IMAGE_SCALING, 0),
        ] {
            let before = p.get(id).unwrap();
            p.set(id, Some(value)).unwrap();
            assert_eq!(p.get(id).unwrap(), Some(value), "{name}");
            p.set(id, before).unwrap();
            assert_eq!(p.get(id).unwrap(), before, "{name} reset");
            println!("{name}: was {before:?}, set and reset fine");
        }
        // A fresh session proves the driver's stored settings were never touched.
        assert_eq!(Profile::open().unwrap().get(PRERENDER_LIMIT).unwrap(), p.get(PRERENDER_LIMIT).unwrap());
    }
}
