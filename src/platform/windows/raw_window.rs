use ::windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use ::windows::Win32::System::LibraryLoader::GetModuleHandleW;
use ::windows::Win32::UI::WindowsAndMessaging::{
    CREATESTRUCTW, CreateWindowExW, DefWindowProcW, DestroyWindow, GWLP_USERDATA,
    GetWindowLongPtrW, IDC_ARROW, LoadCursorW, RegisterClassExW, SetWindowLongPtrW,
    WINDOW_EX_STYLE, WINDOW_STYLE, WM_NCCREATE, WM_NCDESTROY, WNDCLASSEXW,
};
use ::windows::core::{PCWSTR, Result};

pub(super) struct Message {
    pub hwnd: HWND,
    pub id: u32,
    pub wparam: WPARAM,
    pub lparam: LPARAM,
}

pub(super) type Handler = Box<dyn Fn(&Message) -> Option<LRESULT>>;

pub(super) struct WindowClass {
    pub name: PCWSTR,
    pub ex_style: WINDOW_EX_STYLE,
    pub style: WINDOW_STYLE,
}

pub(super) struct RawWindow {
    hwnd: HWND,
    handler: *mut Handler,
}

impl RawWindow {
    pub(super) fn create(class: &WindowClass, handler: Handler) -> Result<Self> {
        let instance = unsafe { GetModuleHandleW(None)? };
        let registration = WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(window_proc),
            hInstance: instance.into(),
            hCursor: unsafe { LoadCursorW(None, IDC_ARROW)? },
            lpszClassName: class.name,
            ..Default::default()
        };
        unsafe { RegisterClassExW(&registration) };

        let handler = Box::into_raw(Box::new(handler));
        let created = unsafe {
            CreateWindowExW(
                class.ex_style,
                class.name,
                PCWSTR::null(),
                class.style,
                0,
                0,
                0,
                0,
                None,
                None,
                Some(instance.into()),
                Some(handler.cast_const().cast()),
            )
        };
        match created {
            Ok(hwnd) => Ok(Self { hwnd, handler }),
            Err(error) => {
                drop(unsafe { Box::from_raw(handler) });
                Err(error)
            }
        }
    }

    pub(super) fn hwnd(&self) -> HWND {
        self.hwnd
    }
}

impl Drop for RawWindow {
    fn drop(&mut self) {
        unsafe {
            let _ = DestroyWindow(self.hwnd);
            drop(Box::from_raw(self.handler));
        }
    }
}

// The handler pointer travels through CreateWindowExW into GWLP_USERDATA and stays valid until
// RawWindow::drop, which destroys the window before freeing it; WM_NCDESTROY clears the slot.
unsafe extern "system" fn window_proc(
    hwnd: HWND,
    id: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    unsafe {
        if id == WM_NCCREATE {
            let create = &*(lparam.0 as *const CREATESTRUCTW);
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, create.lpCreateParams as isize);
        }
        let handler = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const Handler;
        if id == WM_NCDESTROY {
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
        }
        if let Some(handler) = handler.as_ref()
            && let Some(result) = handler(&Message {
                hwnd,
                id,
                wparam,
                lparam,
            })
        {
            return result;
        }
        DefWindowProcW(hwnd, id, wparam, lparam)
    }
}
