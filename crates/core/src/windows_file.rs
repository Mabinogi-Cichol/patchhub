use std::{fs::File, io};

#[repr(C)]
pub(crate) struct FileInformation {
    pub(crate) attributes: u32,
    pub(crate) times: [u32; 6],
    pub(crate) volume: u32,
    pub(crate) size_high: u32,
    pub(crate) size_low: u32,
    pub(crate) links: u32,
    pub(crate) index_high: u32,
    pub(crate) index_low: u32,
}
pub(crate) fn information(file: &File) -> io::Result<FileInformation> {
    use std::os::windows::io::AsRawHandle;
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetFileInformationByHandle(
            handle: *mut std::ffi::c_void,
            info: *mut FileInformation,
        ) -> i32;
    }
    let mut info = unsafe { std::mem::zeroed() };
    if unsafe { GetFileInformationByHandle(file.as_raw_handle(), &mut info) } == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(info)
}
