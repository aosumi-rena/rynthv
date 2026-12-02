use std::{ffi::c_void, io, os::windows::ffi::OsStrExt, path::Path, ptr};

#[link(name = "advapi32")]
unsafe extern "system" {
    fn OpenProcessToken(process: isize, access: u32, token: *mut isize) -> i32;
    fn GetTokenInformation(
        token: isize,
        class: u32,
        buffer: *mut c_void,
        len: u32,
        needed: *mut u32,
    ) -> i32;
    fn ConvertSidToStringSidW(sid: *mut c_void, text: *mut *mut u16) -> i32;
    fn ConvertStringSecurityDescriptorToSecurityDescriptorW(
        text: *const u16,
        rev: u32,
        descriptor: *mut *mut c_void,
        size: *mut u32,
    ) -> i32;
    fn SetFileSecurityW(path: *const u16, info: u32, descriptor: *mut c_void) -> i32;
}
#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetCurrentProcess() -> isize;
    fn CloseHandle(handle: isize) -> i32;
    fn LocalFree(ptr: *mut c_void) -> *mut c_void;
}

fn current_sid() -> io::Result<String> {
    unsafe {
        let mut token = 0;
        if OpenProcessToken(GetCurrentProcess(), 8, &mut token) == 0 {
            return Err(io::Error::last_os_error());
        }
        let mut size = 0;
        GetTokenInformation(token, 1, ptr::null_mut(), 0, &mut size);
        let mut data = vec![0usize; (size as usize).div_ceil(size_of::<usize>())];
        let ok = GetTokenInformation(token, 1, data.as_mut_ptr().cast(), size, &mut size);
        let err = io::Error::last_os_error();
        CloseHandle(token);
        if ok == 0 || data.is_empty() {
            return Err(err);
        }
        let mut text = ptr::null_mut();
        if ConvertSidToStringSidW(data[0] as *mut c_void, &mut text) == 0 {
            return Err(io::Error::last_os_error());
        }
        let mut len = 0;
        while *text.add(len) != 0 {
            len += 1;
        }
        let sid = String::from_utf16_lossy(std::slice::from_raw_parts(text, len));
        LocalFree(text.cast());
        Ok(sid)
    }
}

pub(super) fn restrict_directory(path: &Path) -> io::Result<()> {
    let sddl: Vec<_> = format!("D:P(A;OICI;FA;;;{})", current_sid()?)
        .encode_utf16()
        .chain(Some(0))
        .collect();
    let path: Vec<_> = path.as_os_str().encode_wide().chain(Some(0)).collect();
    unsafe {
        let mut descriptor = ptr::null_mut();
        if ConvertStringSecurityDescriptorToSecurityDescriptorW(
            sddl.as_ptr(),
            1,
            &mut descriptor,
            ptr::null_mut(),
        ) == 0
        {
            return Err(io::Error::last_os_error());
        }
        let ok = SetFileSecurityW(path.as_ptr(), 0x8000_0004, descriptor);
        let error = io::Error::last_os_error();
        LocalFree(descriptor);
        if ok == 0 { Err(error) } else { Ok(()) }
    }
}
