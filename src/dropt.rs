//! Receptor OLE: la rueda es un destino de "soltar archivos".

use std::os::windows::ffi::OsStringExt;
use std::path::PathBuf;

use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::System::Com::*;
use windows::Win32::System::Ole::*;
use windows::Win32::System::SystemServices::MODIFIERKEYS_FLAGS;
use windows::Win32::UI::Shell::{DragQueryFileW, HDROP};

#[implement(IDropTarget)]
pub struct DropTarget;

fn read_files(data: Option<&IDataObject>) -> Vec<PathBuf> {
    let mut files = vec![];
    let Some(data) = data else { return files };
    let fmt = FORMATETC {
        cfFormat: CF_HDROP.0 as u16,
        ptd: std::ptr::null_mut(),
        dwAspect: DVASPECT_CONTENT.0 as u32,
        lindex: -1,
        tymed: TYMED_HGLOBAL.0 as u32,
    };
    unsafe {
        let Ok(mut medium) = data.GetData(&fmt) else { return files };
        let hdrop = HDROP(medium.u.hGlobal.0 as _);
        let count = DragQueryFileW(hdrop, 0xFFFF_FFFF, None);
        for i in 0..count {
            let len = DragQueryFileW(hdrop, i, None) as usize;
            let mut buf = vec![0u16; len + 1];
            DragQueryFileW(hdrop, i, Some(&mut buf));
            files.push(PathBuf::from(std::ffi::OsString::from_wide(&buf[..len])));
        }
        ReleaseStgMedium(&mut medium);
    }
    files
}

#[allow(non_snake_case)]
impl IDropTarget_Impl for DropTarget_Impl {
    fn DragEnter(&self, pdataobj: Option<&IDataObject>, _key: MODIFIERKEYS_FLAGS, pt: &POINTL, pdweffect: *mut DROPEFFECT) -> Result<()> {
        crate::guard((), || {
            crate::on_enter(read_files(pdataobj));
            crate::on_over(pt.x, pt.y);
        });
        unsafe { *pdweffect = DROPEFFECT_COPY };
        Ok(())
    }

    fn DragOver(&self, _key: MODIFIERKEYS_FLAGS, pt: &POINTL, pdweffect: *mut DROPEFFECT) -> Result<()> {
        crate::guard((), || crate::on_over(pt.x, pt.y));
        unsafe { *pdweffect = DROPEFFECT_COPY };
        Ok(())
    }

    fn DragLeave(&self) -> Result<()> {
        crate::guard((), crate::on_leave);
        Ok(())
    }

    fn Drop(&self, pdataobj: Option<&IDataObject>, _key: MODIFIERKEYS_FLAGS, pt: &POINTL, pdweffect: *mut DROPEFFECT) -> Result<()> {
        crate::guard((), || crate::on_drop(read_files(pdataobj), pt.x, pt.y));
        unsafe { *pdweffect = DROPEFFECT_COPY };
        Ok(())
    }
}
