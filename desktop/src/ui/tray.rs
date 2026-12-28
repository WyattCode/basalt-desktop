//! The icon in the Windows notification area that stands for the window while it is hidden. A click opens Basalt
//! again; a right click offers to open or quit it. Other systems have no tray here, so closing quits there.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Event {
    Open,
    Quit,
}

#[cfg(windows)]
pub(super) use windows::Tray;

#[cfg(not(windows))]
pub(super) struct Tray(std::convert::Infallible);

#[cfg(not(windows))]
impl Tray {
    pub fn new(_events: async_channel::Sender<Event>) -> Result<Option<Self>, String> {
        Ok(None)
    }
    pub fn hide(&self, _window: &gpui::Window) -> Result<(), String> {
        match self.0 {}
    }
    pub fn show(&self, _window: &gpui::Window) {
        match self.0 {}
    }
}

#[cfg(windows)]
mod windows {
    use super::Event;
    use basalt_desktop::i18n::t;
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use std::{
        io, mem, ptr,
        sync::{
            OnceLock,
            atomic::{AtomicBool, Ordering},
        },
    };
    use windows_sys::Win32::{
        Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM},
        System::LibraryLoader::GetModuleHandleW,
        UI::{
            Shell::{NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NOTIFYICONDATAW, Shell_NotifyIconW},
            WindowsAndMessaging::{
                AppendMenuW, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyMenu, GetCursorPos, IsIconic,
                LoadIconW, MF_STRING, PostMessageW, RegisterClassW, RegisterWindowMessageW, SW_HIDE, SW_RESTORE,
                SW_SHOW, SetForegroundWindow, ShowWindowAsync, TPM_RETURNCMD, TPM_RIGHTBUTTON, TrackPopupMenu, WM_APP,
                WM_LBUTTONUP, WM_NULL, WM_RBUTTONUP, WNDCLASSW,
            },
        },
    };

    const CALLBACK: u32 = WM_APP + 1;
    const ICON: u32 = 1;
    const OPEN: usize = 1;
    const QUIT: usize = 2;

    /// What the window procedure reaches: one tray per process.
    struct Shared {
        events: async_channel::Sender<Event>,
        /// The icon is in the notification area.
        shown: AtomicBool,
        /// Explorer broadcasts this when it starts again, having lost every icon.
        taskbar_created: u32,
    }
    static SHARED: OnceLock<Shared> = OnceLock::new();

    pub(in super::super) struct Tray {
        /// A window that is never shown, which the notification area sends its clicks to.
        owner: HWND,
    }

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain([0]).collect()
    }

    fn entry(owner: HWND) -> NOTIFYICONDATAW {
        // SAFETY: an all-zero NOTIFYICONDATAW is valid, and the icon is resource 1 of this executable.
        let mut data: NOTIFYICONDATAW = unsafe { mem::zeroed() };
        data.cbSize = mem::size_of::<NOTIFYICONDATAW>() as u32;
        data.hWnd = owner;
        data.uID = ICON;
        data.uFlags = NIF_ICON | NIF_MESSAGE | NIF_TIP;
        data.uCallbackMessage = CALLBACK;
        data.hIcon = unsafe { LoadIconW(GetModuleHandleW(ptr::null()), ptr::without_provenance(1)) };
        for (to, from) in data.szTip.iter_mut().zip(wide("Basalt")) {
            *to = from;
        }
        data
    }

    fn add(owner: HWND) -> bool {
        // SAFETY: the data is complete and lives across the call.
        unsafe { Shell_NotifyIconW(NIM_ADD, &entry(owner)) != 0 }
    }

    fn remove(owner: HWND) {
        // SAFETY: as in `add`. Removing an icon that is not there does nothing.
        unsafe { Shell_NotifyIconW(NIM_DELETE, &entry(owner)) };
    }

    fn handle(window: &gpui::Window) -> Option<HWND> {
        match HasWindowHandle::window_handle(window).ok()?.as_raw() {
            RawWindowHandle::Win32(h) => Some(h.hwnd.get() as HWND),
            _ => None,
        }
    }

    /// The menu of a right click. It runs its own message loop until the user picks or looks away.
    unsafe fn menu(owner: HWND) -> Option<Event> {
        // SAFETY: the menu and its strings live until it is destroyed here.
        unsafe {
            let menu = CreatePopupMenu();
            if menu.is_null() {
                return None;
            }
            let (open, quit) = (wide(t("Open Basalt")), wide(t("Quit Basalt")));
            AppendMenuW(menu, MF_STRING, OPEN, open.as_ptr());
            AppendMenuW(menu, MF_STRING, QUIT, quit.as_ptr());
            let mut at = POINT { x: 0, y: 0 };
            GetCursorPos(&mut at);
            // Without the foreground the menu would not close on a click elsewhere.
            SetForegroundWindow(owner);
            let flags = TPM_RETURNCMD | TPM_RIGHTBUTTON;
            let picked = TrackPopupMenu(menu, flags, at.x, at.y, 0, owner, ptr::null()) as usize;
            PostMessageW(owner, WM_NULL, 0, 0);
            DestroyMenu(menu);
            match picked {
                OPEN => Some(Event::Open),
                QUIT => Some(Event::Quit),
                _ => None,
            }
        }
    }

    unsafe extern "system" fn receive(owner: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
        if let Some(shared) = SHARED.get() {
            if message == CALLBACK {
                let event = match l as u32 {
                    WM_LBUTTONUP => Some(Event::Open),
                    // SAFETY: called on the thread that owns the window.
                    WM_RBUTTONUP => unsafe { menu(owner) },
                    _ => None,
                };
                if let Some(event) = event {
                    let _ = shared.events.try_send(event);
                }
                return 0;
            }
            if message == shared.taskbar_created && shared.shown.load(Ordering::Relaxed) {
                add(owner);
            }
        }
        // SAFETY: passes the message on unchanged.
        unsafe { DefWindowProcW(owner, message, w, l) }
    }

    impl Tray {
        /// Call on the thread that runs the window's messages.
        pub fn new(events: async_channel::Sender<Event>) -> Result<Option<Self>, String> {
            let failed = || format!("{} {}", t("Could not set up the system tray."), io::Error::last_os_error());
            // SAFETY: the class name and procedure live for the whole process.
            let owner = unsafe {
                let taskbar_created = RegisterWindowMessageW(wide("TaskbarCreated").as_ptr());
                if SHARED.set(Shared { events, shown: AtomicBool::new(false), taskbar_created }).is_err() {
                    return Ok(None);
                }
                let name = wide("BasaltTray");
                let instance = GetModuleHandleW(ptr::null());
                let mut class: WNDCLASSW = mem::zeroed();
                class.lpfnWndProc = Some(receive);
                class.hInstance = instance;
                class.lpszClassName = name.as_ptr();
                if RegisterClassW(&class) == 0 {
                    return Err(failed());
                }
                CreateWindowExW(
                    0,
                    name.as_ptr(),
                    name.as_ptr(),
                    0,
                    0,
                    0,
                    0,
                    0,
                    ptr::null_mut(),
                    ptr::null_mut(),
                    instance,
                    ptr::null(),
                )
            };
            if owner.is_null() {
                return Err(failed());
            }
            Ok(Some(Self { owner }))
        }

        /// Put the icon up and take the window off the screen and the taskbar. The window stays when the icon
        /// cannot be added, since nothing would bring it back.
        pub fn hide(&self, window: &gpui::Window) -> Result<(), String> {
            let shared = SHARED.get();
            let hwnd = handle(window);
            let (Some(shared), Some(hwnd)) = (shared, hwnd) else {
                return Err(t("Could not minimize to the system tray.").into());
            };
            if !shared.shown.load(Ordering::Relaxed) && !add(self.owner) {
                return Err(t("Could not minimize to the system tray.").into());
            }
            shared.shown.store(true, Ordering::Relaxed);
            // SAFETY: posted, so the window handles it after the current event is done.
            unsafe { ShowWindowAsync(hwnd, SW_HIDE) };
            Ok(())
        }

        /// Bring a hidden window back; a window that is showing stays as it is.
        pub fn show(&self, window: &gpui::Window) {
            let Some(shared) = SHARED.get() else { return };
            if !shared.shown.swap(false, Ordering::Relaxed) {
                return;
            }
            remove(self.owner);
            if let Some(hwnd) = handle(window) {
                // SAFETY: a live window of this process. SW_RESTORE would also unmaximize, so it is only for a
                // minimized one.
                unsafe {
                    ShowWindowAsync(hwnd, if IsIconic(hwnd) != 0 { SW_RESTORE } else { SW_SHOW });
                    SetForegroundWindow(hwnd);
                }
            }
        }
    }

    impl Drop for Tray {
        fn drop(&mut self) {
            remove(self.owner);
        }
    }
}
