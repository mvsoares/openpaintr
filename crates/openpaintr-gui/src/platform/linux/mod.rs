//! Linux: Wayland or X11, a Wayland clipboard reader, copied files, and file
//! dialogs that match extensions case by case.

use std::io;

use openpaintr_core::Pixel;

use crate::selection::Point;

mod clipboard;
mod files;

/// Largest image taken from the clipboard or from a copied file.
const MAX_IMAGE_BYTES: u64 = 512 * 1024 * 1024;

/// Reads what other programs copy on Wayland, where `arboard` cannot without
/// focus, and copied image files.
pub(crate) struct SystemClipboard {
    wayland: Option<clipboard::Clipboard>,
}

impl SystemClipboard {
    pub(crate) fn new() -> Self {
        Self { wayland: None }
    }

    pub(crate) fn attach_window(&mut self, window: &eframe::CreationContext<'_>) {
        self.wayland = clipboard::Clipboard::new(window);
    }

    /// Keeps up with the system clipboard; called on every frame.
    pub(crate) fn poll(&mut self) {
        if let Some(wayland) = &mut self.wayland {
            wayland.dispatch();
        }
    }

    /// Forgets what was offered before this program put something.
    pub(crate) fn supersede_selection(&mut self) {
        if let Some(wayland) = &mut self.wayland {
            wayland.supersede_selection();
        }
    }

    pub(crate) fn get_image(&mut self) -> io::Result<Option<(Point, Vec<Pixel>)>> {
        match &mut self.wayland {
            Some(wayland) => wayland.get_image(),
            None => Ok(None),
        }
    }

    /// The image file that a file manager copied, when the clipboard holds no
    /// image itself.
    pub(crate) fn image_from_files(
        &mut self,
        system: &mut arboard::Clipboard,
    ) -> io::Result<Option<(Point, Vec<Pixel>)>> {
        if let Ok(paths) = system.get().file_list()
            && let [path] = paths.as_slice()
        {
            return files::read_image(path);
        }
        Ok(None)
    }
}

/// Names the window after the desktop entry's `StartupWMClass`, so that GNOME
/// matches the two for the icon and for pinning to the dash. Chooses X11 or
/// Wayland when the environment asks for one, and X11 under WSLg, whose
/// Wayland compositor misplaces the window's decorations when it is maximized
/// or made fullscreen.
pub(crate) fn configure_event_loop(options: &mut eframe::NativeOptions) {
    options.viewport = std::mem::take(&mut options.viewport).with_app_id("openpaintr");
    use winit::platform::{
        wayland::EventLoopBuilderExtWayland as _, x11::EventLoopBuilderExtX11 as _,
    };
    let explicit = explicit_backend_env();
    let is_wsl = is_wsl();
    let has_x11 = std::env::var_os("DISPLAY").is_some_and(|v| !v.is_empty());
    if let Some(use_x11) = backend_choice(explicit.as_deref(), is_wsl, has_x11) {
        options.event_loop_builder = Some(Box::new(move |builder| {
            if use_x11 {
                builder.with_x11();
            } else {
                builder.with_wayland();
            }
        }));
    }
}

fn explicit_backend_env() -> Option<String> {
    std::env::var("OPENPAINTR_BACKEND")
        .ok()
        .or_else(|| std::env::var("OPENPAINT_BACKEND").ok())
        .or_else(|| std::env::var("WINIT_UNIX_BACKEND").ok())
}

/// Whether the program runs under WSL, whose graphics go through a translation
/// layer of their own.
fn is_wsl() -> bool {
    std::env::var_os("WSL_INTEROP").is_some()
        || std::env::var_os("WSL_DISTRO_NAME").is_some()
        || std::env::var_os("WSL2_GUI_APPS_ENABLED").is_some()
}

/// Whether `winit` is expected to connect to Wayland rather than X11.
fn uses_wayland(
    explicit_backend: Option<&str>,
    is_wsl: bool,
    has_x11_display: bool,
    has_wayland_display: bool,
) -> bool {
    match backend_choice(explicit_backend, is_wsl, has_x11_display) {
        Some(true) => false,
        Some(false) => true,
        None => has_wayland_display,
    }
}

/// Whether *Automatic* should prefer OpenGL over Vulkan on a Wayland session
/// given the available Vulkan adapters.
///
/// Transparent borderless `wgpu` windows on Wayland (`AutoVsync` / `Fifo` +
/// `PreMultiplied` alpha) can stall event dispatch on Mesa Vulkan WSI drivers
/// (`anv`, `radv`, `nvk`, `llvmpipe`) and on hybrid integrated+discrete setups
/// where the compositor and `wgpu` run on different GPUs. Single-GPU
/// proprietary drivers (such as desktop NVIDIA) keep Vulkan by default, and
/// users can always override via Preferences or `OPENPAINTR_RENDERER`.
fn wayland_vulkan_prefers_opengl(adapters: &[wgpu::AdapterInfo]) -> bool {
    let mut has_integrated = false;
    let mut has_discrete = false;
    let mut has_mesa_or_intel = false;
    for info in adapters {
        match info.device_type {
            wgpu::DeviceType::IntegratedGpu => has_integrated = true,
            wgpu::DeviceType::DiscreteGpu => has_discrete = true,
            _ => continue,
        }
        let is_mesa_or_intel = |s: &str| {
            let lower = s.to_ascii_lowercase();
            lower.contains("mesa") || lower.contains("intel")
        };
        if info.vendor == 0x8086
            || is_mesa_or_intel(&info.driver)
            || is_mesa_or_intel(&info.driver_info)
        {
            has_mesa_or_intel = true;
        }
    }
    let has_hw_gpu = has_integrated || has_discrete;
    !has_hw_gpu || (has_integrated && has_discrete) || has_mesa_or_intel
}

/// Whether *Automatic* starts with OpenGL rather than the native renderer:
/// under WSL, where WSLg's OpenGL is the better-tested path, or on Linux
/// Wayland sessions whose Vulkan adapter uses Mesa/Intel, software rendering,
/// or a hybrid integrated+discrete GPU pair.
pub(crate) fn prefers_opengl() -> bool {
    let is_wsl = is_wsl();
    if is_wsl {
        return true;
    }
    let explicit = explicit_backend_env();
    let has_x11 = std::env::var_os("DISPLAY").is_some_and(|v| !v.is_empty());
    let has_wayland = std::env::var_os("WAYLAND_DISPLAY").is_some_and(|v| !v.is_empty());
    if !uses_wayland(explicit.as_deref(), is_wsl, has_x11, has_wayland) {
        return false;
    }
    let descriptor = graphics_instance();
    if !descriptor.backends.contains(wgpu::Backends::VULKAN) {
        return false;
    }
    let instance = wgpu::Instance::new(&descriptor);
    let infos: Vec<wgpu::AdapterInfo> = instance
        .enumerate_adapters(wgpu::Backends::VULKAN)
        .into_iter()
        .map(|adapter| adapter.get_info())
        .collect();
    wayland_vulkan_prefers_opengl(&infos)
}

/// The graphics interface of the native renderer: Vulkan, which Mesa and
/// NVIDIA's driver provide. `WGPU_BACKEND` overrides it, to diagnose a driver.
pub(crate) fn graphics_instance() -> wgpu::InstanceDescriptor {
    wgpu::InstanceDescriptor {
        backends: wgpu::Backends::from_env().unwrap_or(wgpu::Backends::VULKAN),
        flags: wgpu::InstanceFlags::from_build_config().with_env(),
        backend_options: wgpu::BackendOptions::from_env_or_default(),
        memory_budget_thresholds: wgpu::MemoryBudgetThresholds::default(),
    }
}

/// `Some(true)` for X11, `Some(false)` for Wayland, `None` to let the toolkit
/// choose.
fn backend_choice(
    explicit_backend: Option<&str>,
    is_wsl: bool,
    has_x11_display: bool,
) -> Option<bool> {
    match explicit_backend.map(str::trim) {
        Some(backend) if backend.eq_ignore_ascii_case("x11") => Some(true),
        Some(backend) if backend.eq_ignore_ascii_case("wayland") => Some(false),
        _ if is_wsl && has_x11_display => Some(true),
        _ => None,
    }
}

/// The desktop portal and GTK match patterns case by case, so each letter
/// stands for both cases: `PHOTO.JPG` is listed with the `jpg` files.
pub(crate) fn dialog_pattern(extension: &str) -> String {
    extension
        .chars()
        .map(|c| {
            if c.is_ascii_alphabetic() {
                format!("[{}{}]", c.to_ascii_lowercase(), c.to_ascii_uppercase())
            } else {
                c.to_string()
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_native_renderer_uses_vulkan() {
        if std::env::var_os("WGPU_BACKEND").is_none() {
            assert_eq!(graphics_instance().backends, wgpu::Backends::VULKAN);
        }
    }

    #[test]
    fn wslg_prefers_x11() {
        assert_eq!(backend_choice(None, true, true), Some(true));
        assert_eq!(backend_choice(None, true, false), None);
        assert_eq!(backend_choice(Some("wayland"), true, true), Some(false));
        assert_eq!(backend_choice(Some("x11"), false, false), Some(true));
        assert_eq!(backend_choice(None, false, true), None);
    }

    #[test]
    fn file_dialogs_list_extensions_in_either_case() {
        assert_eq!(
            ["jpg", "JPEG", "mp4"].map(dialog_pattern),
            ["[jJ][pP][gG]", "[jJ][pP][eE][gG]", "[mM][pP]4"]
        );
    }

    #[test]
    fn wayland_detection_respects_explicit_backend_and_wsl() {
        assert!(uses_wayland(None, false, true, true));
        assert!(!uses_wayland(None, false, true, false));
        assert!(!uses_wayland(Some("x11"), false, true, true));
        assert!(uses_wayland(Some("wayland"), false, true, false));
        assert!(!uses_wayland(None, true, true, true));
        assert!(uses_wayland(Some("wayland"), true, true, true));
    }

    #[test]
    fn wayland_vulkan_probe_keeps_single_proprietary_gpu_and_prefers_opengl_for_mesa_or_hybrid() {
        let adapter = |device_type, vendor, driver: &str, driver_info: &str| wgpu::AdapterInfo {
            name: String::new(),
            vendor,
            device: 0,
            device_type,
            driver: driver.into(),
            driver_info: driver_info.into(),
            backend: wgpu::Backend::Vulkan,
        };
        let nvidia = adapter(
            wgpu::DeviceType::DiscreteGpu,
            0x10de,
            "NVIDIA",
            "570.124.04",
        );
        let intel_mesa = adapter(
            wgpu::DeviceType::IntegratedGpu,
            0x8086,
            "Intel open-source Mesa driver",
            "Mesa 26.2.4",
        );
        let amd_mesa = adapter(wgpu::DeviceType::DiscreteGpu, 0x1002, "radv", "Mesa 26.2.4");
        let llvmpipe = adapter(wgpu::DeviceType::Cpu, 0x10005, "llvmpipe", "Mesa 26.2.4");

        // Single desktop NVIDIA keeps Vulkan default on Wayland.
        assert!(!wayland_vulkan_prefers_opengl(&[
            nvidia.clone(),
            llvmpipe.clone()
        ]));
        // Intel Mesa integrated GPU prefers OpenGL on Wayland.
        assert!(wayland_vulkan_prefers_opengl(&[
            intel_mesa.clone(),
            llvmpipe.clone()
        ]));
        // AMD Mesa prefers OpenGL on Wayland.
        assert!(wayland_vulkan_prefers_opengl(&[amd_mesa, llvmpipe.clone()]));
        // Hybrid integrated + discrete laptop prefers OpenGL on Wayland.
        assert!(wayland_vulkan_prefers_opengl(&[intel_mesa, nvidia]));
        // CPU-only / empty adapter list prefers OpenGL on Wayland.
        assert!(wayland_vulkan_prefers_opengl(&[llvmpipe]));
        assert!(wayland_vulkan_prefers_opengl(&[]));
    }
}
