//! Windows owner and DACL checks for managed policy files and dialer
//! commands. The object must be owned by Administrators or SYSTEM, and no
//! allow ACE for another principal may grant write access or delete children.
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
    ACE_HEADER, ACL, ACL_SIZE_INFORMATION, AclSizeInformation, DACL_SECURITY_INFORMATION, GetAce,
    GetAclInformation, IsWellKnownSid, OWNER_SECURITY_INFORMATION, PSECURITY_DESCRIPTOR, PSID,
    WinBuiltinAdministratorsSid, WinLocalSystemSid,
};
use windows_sys::Win32::Storage::FileSystem::{
    DELETE, FILE_APPEND_DATA, FILE_DELETE_CHILD, FILE_WRITE_ATTRIBUTES, FILE_WRITE_DATA,
    FILE_WRITE_EA, WRITE_DAC, WRITE_OWNER,
};

/// Why a Windows object failed the managed policy trust check.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PolicyTrustError {
    Owner,
    Writable,
    Unreadable,
}

/// Write rights plus child deletion (for directory DACLs) that may belong
/// only to Administrators or SYSTEM.
const WRITE_MASK: u32 = FILE_WRITE_DATA
    | FILE_APPEND_DATA
    | FILE_WRITE_EA
    | FILE_WRITE_ATTRIBUTES
    | FILE_DELETE_CHILD
    | DELETE
    | WRITE_DAC
    | WRITE_OWNER
    | GENERIC_WRITE
    | GENERIC_ALL;

const SECURITY_SID_REVISION: u8 = 1;
const SID_MAX_SUB_AUTHORITIES: u8 = 15;
const ACCESS_ALLOWED_ACE_TYPE: u8 = 0;
const ACCESS_ALLOWED_OBJECT_ACE_TYPE: u8 = 5;
const ACCESS_ALLOWED_CALLBACK_ACE_TYPE: u8 = 9;
const ACCESS_ALLOWED_CALLBACK_OBJECT_ACE_TYPE: u8 = 11;
const ACE_OBJECT_TYPE_PRESENT: u32 = 1;
const ACE_INHERITED_OBJECT_TYPE_PRESENT: u32 = 2;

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
        // SAFETY: GetAce returned a valid ACE pointer; its header is the
        // common prefix of every ACE and AceSize bounds the ACE bytes.
        let ace_size = unsafe { (*ace.cast::<ACE_HEADER>()).AceSize };
        let ace_size = usize::from(ace_size);
        if ace_size < std::mem::size_of::<ACE_HEADER>() {
            return Err(PolicyTrustError::Unreadable);
        }
        // SAFETY: The ACL owns this ACE and AceSize bytes are valid there.
        let bytes = unsafe { std::slice::from_raw_parts(ace.cast::<u8>(), ace_size) };
        let Some((mask, sid_offset)) = parse_allow_ace(bytes)? else {
            continue;
        };
        let sid: PSID = bytes
            .get(sid_offset..)
            .map(|rest| rest.as_ptr().cast_mut().cast())
            .ok_or(PolicyTrustError::Unreadable)?;
        // SAFETY: parse_allow_ace validated the SID bounds inside this ACE.
        let trusted = unsafe { is_admin_or_system(sid) };
        if mask & WRITE_MASK != 0 && !trusted {
            return Err(PolicyTrustError::Writable);
        }
    }
    Ok(())
}

/// Returns `(mask, sid offset)` for an allow ACE, `None` for an ACE that
/// cannot grant access, and `Unreadable` for malformed or unknown ACEs.
fn parse_allow_ace(bytes: &[u8]) -> Result<Option<(u32, usize)>, PolicyTrustError> {
    let header = bytes.get(..4).ok_or(PolicyTrustError::Unreadable)?;
    let ace_type = *header.first().ok_or(PolicyTrustError::Unreadable)?;
    let size_bytes = header.get(2..4).ok_or(PolicyTrustError::Unreadable)?;
    let size_bytes: [u8; 2] = size_bytes
        .try_into()
        .map_err(|_| PolicyTrustError::Unreadable)?;
    let declared = usize::from(u16::from_le_bytes(size_bytes));
    if declared != bytes.len() {
        return Err(PolicyTrustError::Unreadable);
    }
    match ace_type {
        ACCESS_ALLOWED_ACE_TYPE | ACCESS_ALLOWED_CALLBACK_ACE_TYPE => {
            let mask = read_u32(bytes, 4)?;
            validate_sid(bytes, 8)?;
            Ok(Some((mask, 8)))
        }
        ACCESS_ALLOWED_OBJECT_ACE_TYPE | ACCESS_ALLOWED_CALLBACK_OBJECT_ACE_TYPE => {
            let mask = read_u32(bytes, 4)?;
            let flags = read_u32(bytes, 8)?;
            if flags & !(ACE_OBJECT_TYPE_PRESENT | ACE_INHERITED_OBJECT_TYPE_PRESENT) != 0 {
                return Err(PolicyTrustError::Unreadable);
            }
            let mut offset = 12usize;
            if flags & ACE_OBJECT_TYPE_PRESENT != 0 {
                offset = offset.saturating_add(16);
            }
            if flags & ACE_INHERITED_OBJECT_TYPE_PRESENT != 0 {
                offset = offset.saturating_add(16);
            }
            validate_sid(bytes, offset)?;
            Ok(Some((mask, offset)))
        }
        // Deny, audit, alarm, mandatory label, resource attribute and filter
        // ACEs cannot grant write access.
        1 | 2 | 3 | 6 | 7 | 8 | 10 | 12 | 13 | 14 | 15 | 16 | 17 | 18 | 19 | 20 | 21 => Ok(None),
        // Unknown or compound ACEs could grant access: fail closed.
        _ => Err(PolicyTrustError::Unreadable),
    }
}

fn read_u32(bytes: &[u8], offset: usize) -> Result<u32, PolicyTrustError> {
    let raw = bytes
        .get(offset..offset.saturating_add(4))
        .ok_or(PolicyTrustError::Unreadable)?;
    let raw: [u8; 4] = raw.try_into().map_err(|_| PolicyTrustError::Unreadable)?;
    Ok(u32::from_le_bytes(raw))
}

fn validate_sid(bytes: &[u8], offset: usize) -> Result<(), PolicyTrustError> {
    let header = bytes
        .get(offset..offset.saturating_add(8))
        .ok_or(PolicyTrustError::Unreadable)?;
    let revision = *header.first().ok_or(PolicyTrustError::Unreadable)?;
    let sub_authorities = *header.get(1).ok_or(PolicyTrustError::Unreadable)?;
    if revision != SECURITY_SID_REVISION || sub_authorities > SID_MAX_SUB_AUTHORITIES {
        return Err(PolicyTrustError::Unreadable);
    }
    let size = 8usize.saturating_add(usize::from(sub_authorities).saturating_mul(4));
    (offset.saturating_add(size) <= bytes.len())
        .then_some(())
        .ok_or(PolicyTrustError::Unreadable)
}

/// `true` when the SID is BUILTIN\Administrators or NT AUTHORITY\SYSTEM.
unsafe fn is_admin_or_system(sid: PSID) -> bool {
    if sid.is_null() {
        return false;
    }
    // SAFETY: sid points to a validated SID inside a descriptor or ACE.
    unsafe {
        IsWellKnownSid(sid, WinBuiltinAdministratorsSid) != 0
            || IsWellKnownSid(sid, WinLocalSystemSid) != 0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sid_bytes() -> Vec<u8> {
        vec![SECURITY_SID_REVISION, 1, 0, 0, 0, 0, 0, 0, 1, 0, 0, 0]
    }

    fn ace(ace_type: u8, mask: u32, flags: Option<u32>, prefix_guids: u16) -> Vec<u8> {
        let mut body = Vec::new();
        body.extend_from_slice(&mask.to_le_bytes());
        if let Some(flags) = flags {
            body.extend_from_slice(&flags.to_le_bytes());
            body.extend(std::iter::repeat_n(0u8, usize::from(prefix_guids)));
        }
        body.extend_from_slice(&sid_bytes());
        let size = body
            .len()
            .checked_add(4)
            .and_then(|size| u16::try_from(size).ok())
            .unwrap();
        let mut ace = vec![ace_type, 0];
        ace.extend_from_slice(&size.to_le_bytes());
        ace.extend_from_slice(&body);
        ace
    }

    #[test]
    fn write_mask_includes_delete_child() {
        assert_ne!(WRITE_MASK & FILE_DELETE_CHILD, 0);
    }

    #[test]
    fn allow_ace_types_are_parsed_and_unknown_types_fail_closed() {
        assert_eq!(
            parse_allow_ace(&ace(ACCESS_ALLOWED_ACE_TYPE, FILE_WRITE_DATA, None, 0)).unwrap(),
            Some((FILE_WRITE_DATA, 8))
        );
        assert_eq!(
            parse_allow_ace(&ace(ACCESS_ALLOWED_CALLBACK_ACE_TYPE, DELETE, None, 0)).unwrap(),
            Some((DELETE, 8))
        );
        assert_eq!(
            parse_allow_ace(&ace(ACCESS_ALLOWED_OBJECT_ACE_TYPE, 1, Some(0), 0)).unwrap(),
            Some((1, 12))
        );
        assert_eq!(
            parse_allow_ace(&ace(
                ACCESS_ALLOWED_CALLBACK_OBJECT_ACE_TYPE,
                FILE_DELETE_CHILD,
                Some(ACE_OBJECT_TYPE_PRESENT | ACE_INHERITED_OBJECT_TYPE_PRESENT),
                32
            ))
            .unwrap(),
            Some((FILE_DELETE_CHILD, 44))
        );
        assert_eq!(parse_allow_ace(&ace(1, 0, None, 0)).unwrap(), None);
        assert!(matches!(
            parse_allow_ace(&ace(4, 0, None, 0)),
            Err(PolicyTrustError::Unreadable)
        ));
        let mut bad_flags = ace(ACCESS_ALLOWED_OBJECT_ACE_TYPE, 1, Some(4), 0);
        assert!(matches!(
            parse_allow_ace(&bad_flags),
            Err(PolicyTrustError::Unreadable)
        ));
        bad_flags.truncate(10);
        assert!(matches!(
            parse_allow_ace(&bad_flags),
            Err(PolicyTrustError::Unreadable)
        ));
    }
}
