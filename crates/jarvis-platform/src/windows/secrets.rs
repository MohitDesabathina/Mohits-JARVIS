//! Keys in Windows' own Credential Manager, which encrypts them for this Windows account.

use windows::Win32::Foundation::ERROR_NOT_FOUND;
use windows::Win32::Security::Credentials::{
    CRED_PERSIST_LOCAL_MACHINE, CRED_TYPE_GENERIC, CREDENTIALW, CredDeleteW, CredFree, CredReadW,
    CredWriteW,
};
use windows::core::{HSTRING, PWSTR};

use super::told;

pub fn read(name: &str) -> Option<String> {
    let mut found: *mut CREDENTIALW = std::ptr::null_mut();
    // SAFETY: the name outlives the call. On success Windows returns one valid credential,
    // whose bytes are copied before it is freed once.
    unsafe {
        CredReadW(&HSTRING::from(name), CRED_TYPE_GENERIC, None, &raw mut found).ok()?;
        let size = (*found).CredentialBlobSize as usize;
        let bytes = if size == 0 {
            Vec::new()
        } else {
            std::slice::from_raw_parts((*found).CredentialBlob, size).to_vec()
        };
        CredFree(found.cast());
        String::from_utf8(bytes).ok().filter(|secret| !secret.is_empty())
    }
}

/// Saves a secret, or removes it if there is none.
pub fn write(name: &str, secret: Option<&str>) -> Result<(), String> {
    let mut name: Vec<u16> = name.encode_utf16().chain([0]).collect();
    let target = PWSTR(name.as_mut_ptr());
    let Some(secret) = secret else {
        // SAFETY: the name ends with a zero and outlives the call.
        return match unsafe { CredDeleteW(target, CRED_TYPE_GENERIC, None) } {
            Err(error) if error.code() != ERROR_NOT_FOUND.to_hresult() => Err(told(error)),
            _ => Ok(()),
        };
    };
    let mut bytes = secret.as_bytes().to_vec();
    let credential = CREDENTIALW {
        Type: CRED_TYPE_GENERIC,
        TargetName: target,
        CredentialBlobSize: u32::try_from(bytes.len()).map_err(|_| "That key is too long.")?,
        CredentialBlob: bytes.as_mut_ptr(),
        Persist: CRED_PERSIST_LOCAL_MACHINE,
        ..Default::default()
    };
    // SAFETY: every pointer is a live local with its true size, and Windows copies them.
    unsafe { CredWriteW(&raw const credential, 0) }.map_err(told)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_secret_is_kept_replaced_and_removed() {
        let name = "Mohits-JARVIS test";
        assert_eq!(write(name, None), Ok(()));
        assert_eq!(read(name), None);
        for secret in ["one", "another, longer one"] {
            write(name, Some(secret)).expect("saved");
            assert_eq!(read(name).as_deref(), Some(secret));
        }
        write(name, None).expect("removed");
        assert_eq!(read(name), None);
    }
}
