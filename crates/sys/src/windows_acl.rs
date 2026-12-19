//! Windows owner and DACL checks for managed policy files and dialer
//! commands. The file must be owned by Administrators or SYSTEM, and no
//! allow ACE for another principal may grant write access.
use std::ffi::c_void;
use std::os::windows::ffi::OsStrExt;
use std::os::windows::io::RawHandle;
use std::path::Path;

use windows_sys::Win32::Foundation::{
    GENERIC_ALL, GENERIC_WRITE, HANDLE, HLOCAL, LocalFree, WIN32_ERROR,
};
use windows_sys::Win32::Security::Authorization::{
    GetNamedSecurityInfoW, GetSecurityInfo, SE_FILE_OBJECT,
};
use windows_sys::Win32::Security::{
    ACCESS_ALLOWED_ACE, ACL, ACL_SIZE_INFORMATION, AclSizeInformation, DACL_SECURITY_INFORMATION,
    GetAce, GetAclInformation, IsWellKnownSid, OWNER_SECURITY_INFORMATION, PSECURITY_DESCRIPTOR,
    PSID, WinBuiltinAdministratorsSid, WinLocalSystemSid,
};
use windows_sys::Win32::Storage::FileSystem::{
    DELETE, FILE_APPEND_DATA, FILE_WRITE_ATTRIBUTES, FILE_WRITE_DATA, FILE_WRITE_EA, WRITE_DAC,
    WRITE_OWNER,
};

/// Why a Windows object failed the managed policy trust check.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PolicyTrustError {
    Owner,
    Writable,
    Unreadable,
}

/// Write rights that must belong only to Administrators or SYSTEM.
const WRITE_MASK: u32 = FILE_WRITE_DATA
    | FILE_APPEND_DATA
    | FILE_WRITE_EA
    | FILE_WRITE_ATTRIBUTES
    | DELETE
    | WRITE_DAC
    | WRITE_OWNER
    | GENERIC_WRITE
    | GENERIC_ALL;

const ACCESS_ALLOWED_ACE_TYPE: u8 = 0;

/// Checks the owner and DACL of an open file handle.
pub fn policy_file_trust(handle: RawHandle) -> Result<(), PolicyTrustError> {
    let mut owner: PSID = std::ptr::null_mut();
    let mut dacl: *mut ACL = std::ptr::null_mut();
    let mut descriptor: PSECURITY_DESCRIPTOR = std::ptr::null_mut();
    // SAFETY: The handle is a valid open file handle; the pointers are valid
    // out-pointers. The returned descriptor is freed below.
    let status = unsafe {
        GetSecurityInfo(
            handle as HANDLE,
            SE_FILE_OBJECT,
            OWNER_SECURITY_INFORMATION | DACL_SECURITY_INFORMATION,
            &raw mut owner,
            std::ptr::null_mut(),
            &raw mut dacl,
            std::ptr::null_mut(),
            &raw mut descriptor,
        )
    };
    if status != 0 {
        return Err(PolicyTrustError::Unreadable);
    }
    let result = check_owner_and_dacl(owner, dacl);
    // SAFETY: GetSecurityInfo allocated descriptor with LocalAlloc; free it
    // once after all fields are read.
    unsafe {
        LocalFree(descriptor as HLOCAL);
    }
    result
}

/// Checks the owner and DACL of a path (the parent folder check).
pub fn policy_path_trust(path: &Path) -> Result<(), PolicyTrustError> {
    let wide: Vec<u16> = path
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    let mut owner: PSID = std::ptr::null_mut();
    let mut dacl: *mut ACL = std::ptr::null_mut();
    let mut descriptor: PSECURITY_DESCRIPTOR = std::ptr::null_mut();
    // SAFETY: `wide` is a NUL-terminated UTF-16 path; pointers are valid
    // out-pointers. The returned descriptor is freed below.
    let status: WIN32_ERROR = unsafe {
        GetNamedSecurityInfoW(
            wide.as_ptr(),
            SE_FILE_OBJECT,
            OWNER_SECURITY_INFORMATION | DACL_SECURITY_INFORMATION,
            &raw mut owner,
            std::ptr::null_mut(),
            &raw mut dacl,
            std::ptr::null_mut(),
            &raw mut descriptor,
        )
    };
    if status != 0 {
        return Err(PolicyTrustError::Unreadable);
    }
    let result = check_owner_and_dacl(owner, dacl);
    // SAFETY: GetNamedSecurityInfoW allocated descriptor with LocalAlloc;
    // free it once after all fields are read.
    unsafe {
        LocalFree(descriptor as HLOCAL);
    }
    result
}

fn check_owner_and_dacl(owner: PSID, dacl: *mut ACL) -> Result<(), PolicyTrustError> {
    if owner.is_null() {
        return Err(PolicyTrustError::Owner);
    }
    // SAFETY: owner is a SID pointer from a valid descriptor; the call only
    // reads the SID.
    let owner = unsafe { is_admin_or_system(owner) };
    if !owner {
        return Err(PolicyTrustError::Owner);
    }
    if dacl.is_null() {
        // A null DACL grants everyone access.
        return Err(PolicyTrustError::Writable);
    }
    let mut size = ACL_SIZE_INFORMATION::default();
    // SAFETY: dacl is a valid ACL pointer; `size` is a valid out-buffer of
    // the requested type.
    let ok = unsafe {
        GetAclInformation(
            dacl,
            (&raw mut size).cast::<c_void>(),
            u32::try_from(std::mem::size_of::<ACL_SIZE_INFORMATION>()).unwrap_or(u32::MAX),
            AclSizeInformation,
        )
    };
    if ok == 0 {
        return Err(PolicyTrustError::Unreadable);
    }
    for index in 0..size.AceCount {
        let mut ace: *mut c_void = std::ptr::null_mut();
        // SAFETY: dacl is valid; index is below AceCount; `ace` is a valid
        // out-pointer.
        if unsafe { GetAce(dacl, index, &raw mut ace) } == 0 || ace.is_null() {
            return Err(PolicyTrustError::Unreadable);
        }
        // SAFETY: GetAce returned a valid ACE pointer; header is the common
        // prefix of every ACE.
        let (ace_type, ace_size) = unsafe {
            let header = ace.cast::<windows_sys::Win32::Security::ACE_HEADER>();
            ((*header).AceType, (*header).AceSize)
        };
        if ace_type != ACCESS_ALLOWED_ACE_TYPE {
            continue;
        }
        if usize::from(ace_size) < std::mem::size_of::<ACCESS_ALLOWED_ACE>() {
            return Err(PolicyTrustError::Unreadable);
        }
        // SAFETY: The ACE type and size match ACCESS_ALLOWED_ACE; the SID
        // starts at SidStart.
        let (mask, sid) = unsafe {
            let allowed = &*ace.cast::<ACCESS_ALLOWED_ACE>();
            let sid: PSID = (&raw const allowed.SidStart).cast_mut().cast();
            (allowed.Mask, sid)
        };
        // SAFETY: sid points into the valid ACCESS_ALLOWED_ACE returned by GetAce.
        let trusted = unsafe { is_admin_or_system(sid) };
        if mask & WRITE_MASK != 0 && !trusted {
            return Err(PolicyTrustError::Writable);
        }
    }
    Ok(())
}

/// `true` when the SID is BUILTIN\Administrators or NT AUTHORITY\SYSTEM.
unsafe fn is_admin_or_system(sid: PSID) -> bool {
    if sid.is_null() {
        return false;
    }
    // SAFETY: sid points to a valid SID from a security descriptor or ACE.
    unsafe {
        IsWellKnownSid(sid, WinBuiltinAdministratorsSid) != 0
            || IsWellKnownSid(sid, WinLocalSystemSid) != 0
    }
}
