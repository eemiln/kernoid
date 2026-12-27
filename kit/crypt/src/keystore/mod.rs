// SPDX-License-Identifier: MIT
//! The system's key store, in kernoid's own code (the feature `keystore`): secrets kept by a service and an account –
//! the Keychain on macOS and iOS (through security-framework), the Credential Manager on Windows (through
//! windows-sys), the Secret Service over D-Bus elsewhere on Unix (`secret_service`, on kernoid-dbus). Android's
//! Keystore is reached from Java, not from here: there the functions answer with an error.
//!
//! A failure says whether there is no key store to reach, whether it stayed locked or refused, or what else ([`Error`]):
//! a program may keep its secret elsewhere where there is none, but not where the person said no.
//!
//! kernoid's terminal app and kernoid's apps (through the bridge of the kit) keep their logins and the keys of their
//! vaults here. The calls block – a prompt to unlock the Secret Service can wait for the person –, so call them off an
//! async runtime's threads (`spawn_blocking`).
//!
//! The only unsafe code of the crate is here, in the Windows part – calls of the C interface of the Credential
//! Manager, each with what it relies on.

#[cfg(all(unix, not(any(target_os = "macos", target_os = "ios", target_os = "android"))))]
pub mod secret_service;

/// Why the key store did not do what it was asked. The text is for the person.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum Error {
    /// There is no key store here, it does not answer, or it has no collection to keep anything in.
    #[error("{0}")]
    Unreachable(String),
    /// It is locked and was not unlocked, or it, or the person, refused.
    #[error("{0}")]
    Refused(String),
    #[error("{0}")]
    Other(String),
}

impl Error {
    /// The same, its text after the name of the key store.
    #[allow(dead_code, reason = "Android has none")]
    fn of(self, store: &str) -> Self {
        match self {
            Self::Unreachable(text) => Self::Unreachable(format!("{store}: {text}")),
            Self::Refused(text) => Self::Refused(format!("{store}: {text}")),
            Self::Other(text) => Self::Other(format!("{store}: {text}")),
        }
    }
}

pub type Result<T> = std::result::Result<T, Error>;

/// The secret kept for `service` and `account`, if there is one.
pub fn get(service: &str, account: &str) -> Result<Option<Vec<u8>>> {
    store::get(service, account)
}

/// Whether a secret is kept for `service` and `account`. It is not read, and nothing is unlocked for it: the person is
/// not asked.
pub fn has(service: &str, account: &str) -> Result<bool> {
    store::has(service, account)
}

/// Keeps `secret` for `service` and `account`, replacing what was there.
pub fn set(service: &str, account: &str, secret: &[u8]) -> Result<()> {
    store::set(service, account, secret)
}

/// Forgets the secret kept for `service` and `account` – none is no error.
pub fn delete(service: &str, account: &str) -> Result<()> {
    store::delete(service, account)
}

#[cfg(any(target_os = "macos", target_os = "ios"))]
mod store {
    use super::{Error, Result};
    use security_framework::item::{ItemClass, ItemSearchOptions};
    use security_framework::passwords::{
        PasswordOptions, delete_generic_password_options, generic_password, set_generic_password_options,
    };

    /// errSecItemNotFound.
    const NOT_FOUND: i32 = -25300;

    /// errSecNotAvailable, errSecNoSuchKeychain, errSecNoDefaultKeychain.
    const NO_KEYCHAIN: [i32; 3] = [-25291, -25294, -25307];
    /// errSecUserCanceled, errSecAuthFailed, errSecInteractionNotAllowed, errSecInteractionRequired.
    const REFUSED: [i32; 4] = [-128, -25293, -25308, -25315];

    fn error(error: security_framework::base::Error) -> Error {
        let kind = match error.code() {
            code if NO_KEYCHAIN.contains(&code) => Error::Unreachable,
            code if REFUSED.contains(&code) => Error::Refused,
            _ => Error::Other,
        };
        kind(error.to_string()).of("the Keychain")
    }

    #[cfg(test)]
    #[test]
    fn kinds() {
        let kind = |code| error(security_framework::base::Error::from_code(code));
        assert!(matches!(kind(-25307), Error::Unreachable(_)));
        assert!(matches!(kind(-128), Error::Refused(_)));
        assert!(matches!(kind(-50), Error::Other(text) if text.starts_with("the Keychain: ")));
    }

    /// Asks for the item's reference, not its secret, which alone is protected.
    pub fn has(service: &str, account: &str) -> Result<bool> {
        let mut item = ItemSearchOptions::new();
        item.class(ItemClass::generic_password()).service(service).account(account).load_refs(true);
        match item.search() {
            Ok(found) => Ok(!found.is_empty()),
            Err(error) if error.code() == NOT_FOUND => Ok(false),
            Err(other) => Err(error(other)),
        }
    }

    pub fn get(service: &str, account: &str) -> Result<Option<Vec<u8>>> {
        match generic_password(PasswordOptions::new_generic_password(service, account)) {
            Ok(secret) => Ok(Some(secret)),
            Err(error) if error.code() == NOT_FOUND => Ok(None),
            Err(other) => Err(error(other)),
        }
    }

    /// On macOS an item of the login keychain – the data protection keychain would need a signing team's
    /// entitlement. On iOS an item of this device only, readable after the first unlock (also for work in the
    /// background): it is written anew, since an update cannot change how an item is protected.
    pub fn set(service: &str, account: &str, secret: &[u8]) -> Result<()> {
        #[cfg(target_os = "ios")]
        {
            use security_framework::access_control::{ProtectionMode, SecAccessControl};
            delete(service, account)?;
            let mut options = PasswordOptions::new_generic_password(service, account);
            let protection = SecAccessControl::create_with_protection(
                Some(ProtectionMode::AccessibleAfterFirstUnlockThisDeviceOnly),
                0,
            )
            .map_err(error)?;
            options.set_access_control(protection);
            set_generic_password_options(secret, options).map_err(error)
        }
        #[cfg(not(target_os = "ios"))]
        set_generic_password_options(secret, PasswordOptions::new_generic_password(service, account)).map_err(error)
    }

    pub fn delete(service: &str, account: &str) -> Result<()> {
        match delete_generic_password_options(PasswordOptions::new_generic_password(service, account)) {
            Ok(()) => Ok(()),
            Err(other) if other.code() == NOT_FOUND => Ok(()),
            Err(other) => Err(error(other)),
        }
    }
}

#[cfg(all(unix, not(any(target_os = "macos", target_os = "ios", target_os = "android"))))]
mod store {
    use super::{Error, Result, secret_service::Secrets};
    use std::collections::BTreeMap;

    /// The attributes of an item: the service and the account, as other programs name them.
    fn attributes(service: &str, account: &str) -> BTreeMap<String, String> {
        BTreeMap::from([("service".to_owned(), service.to_owned()), ("username".to_owned(), account.to_owned())])
    }

    fn with<T>(ask: impl FnOnce(&mut Secrets) -> Result<T>) -> Result<T> {
        Secrets::open().and_then(|mut secrets| ask(&mut secrets)).map_err(|error: Error| error.of("the Secret Service"))
    }

    pub fn get(service: &str, account: &str) -> Result<Option<Vec<u8>>> {
        with(|secrets| secrets.get(&attributes(service, account)))
    }

    pub fn has(service: &str, account: &str) -> Result<bool> {
        with(|secrets| secrets.has(&attributes(service, account)))
    }

    pub fn set(service: &str, account: &str, secret: &[u8]) -> Result<()> {
        with(|secrets| secrets.set(&format!("{service} ({account})"), &attributes(service, account), secret))
    }

    pub fn delete(service: &str, account: &str) -> Result<()> {
        with(|secrets| secrets.delete(&attributes(service, account)))
    }
}

#[cfg(windows)]
#[allow(unsafe_code, reason = "the Credential Manager is a C interface; each call says what it relies on")]
mod store {
    use super::{Error, Result};
    use windows_sys::Win32::Foundation::{
        ERROR_ACCESS_DENIED, ERROR_CANCELLED, ERROR_NO_SUCH_LOGON_SESSION, ERROR_NOT_FOUND, GetLastError,
    };
    use windows_sys::Win32::Security::Credentials::{
        CRED_PERSIST_LOCAL_MACHINE, CRED_TYPE_GENERIC, CREDENTIALW, CredDeleteW, CredFree, CredReadW, CredWriteW,
    };

    fn error(code: u32) -> Error {
        let kind = match code {
            // A login without a set of credentials, as a service's or one over the network may be.
            ERROR_NO_SUCH_LOGON_SESSION => Error::Unreachable,
            ERROR_ACCESS_DENIED | ERROR_CANCELLED => Error::Refused,
            _ => Error::Other,
        };
        kind(format!("error {code}")).of("the Credential Manager")
    }

    /// A string as Windows takes it: UTF-16, ended by a zero.
    fn wide(text: &str) -> Vec<u16> {
        text.encode_utf16().chain(std::iter::once(0)).collect()
    }

    /// The name of a credential: `account.service`.
    fn target(service: &str, account: &str) -> Vec<u16> {
        wide(&format!("{account}.{service}"))
    }

    pub fn get(service: &str, account: &str) -> Result<Option<Vec<u8>>> {
        let name = target(service, account);
        let mut credential: *mut CREDENTIALW = std::ptr::null_mut();
        // SAFETY: `name` is a zero-ended UTF-16 string that lives through the call; `credential` is written by the
        // call when it succeeds.
        let found = unsafe { CredReadW(name.as_ptr(), CRED_TYPE_GENERIC, 0, &mut credential) };
        if found == 0 {
            // SAFETY: reads the calling thread's last error, nothing else.
            let code = unsafe { GetLastError() };
            return if code == ERROR_NOT_FOUND { Ok(None) } else { Err(error(code)) };
        }
        // SAFETY: the call succeeded, so `credential` points to a credential whose blob has `CredentialBlobSize`
        // bytes (or is null when there are none); it is freed with `CredFree` once copied, and not used after.
        unsafe {
            let blob = (*credential).CredentialBlob;
            let size = (*credential).CredentialBlobSize as usize;
            let secret = if blob.is_null() { Vec::new() } else { std::slice::from_raw_parts(blob, size).to_vec() };
            CredFree(credential.cast());
            Ok(Some(secret))
        }
    }

    /// The Credential Manager asks nobody: reading is as good as looking.
    pub fn has(service: &str, account: &str) -> Result<bool> {
        Ok(get(service, account)?.is_some())
    }

    pub fn set(service: &str, account: &str, secret: &[u8]) -> Result<()> {
        let mut name = target(service, account);
        let mut user = wide(account);
        let mut blob = secret.to_vec();
        let size = u32::try_from(blob.len()).map_err(|_| Error::Other("a secret too large".into()))?;
        // SAFETY: an all-zero CREDENTIALW is valid (null pointers, no attributes); the fields set below point into
        // `name`, `user` and `blob`, which live through the call. The call copies what it keeps.
        let written = unsafe {
            let mut credential: CREDENTIALW = std::mem::zeroed();
            credential.Type = CRED_TYPE_GENERIC;
            credential.TargetName = name.as_mut_ptr();
            credential.UserName = user.as_mut_ptr();
            credential.CredentialBlobSize = size;
            credential.CredentialBlob = blob.as_mut_ptr();
            credential.Persist = CRED_PERSIST_LOCAL_MACHINE;
            CredWriteW(&credential, 0)
        };
        if written == 0 {
            // SAFETY: reads the calling thread's last error, nothing else.
            return Err(error(unsafe { GetLastError() }));
        }
        Ok(())
    }

    pub fn delete(service: &str, account: &str) -> Result<()> {
        let name = target(service, account);
        // SAFETY: `name` is a zero-ended UTF-16 string that lives through the call.
        if unsafe { CredDeleteW(name.as_ptr(), CRED_TYPE_GENERIC, 0) } == 0 {
            // SAFETY: reads the calling thread's last error, nothing else.
            let code = unsafe { GetLastError() };
            if code != ERROR_NOT_FOUND {
                return Err(error(code));
            }
        }
        Ok(())
    }
}

/// Android keeps its secrets through the Keystore, reached from Java (the kit's `kernoid_native`).
#[cfg(target_os = "android")]
mod store {
    use super::{Error, Result};

    fn none<T>() -> Result<T> {
        Err(Error::Unreachable("on Android the key store is reached from Java (kernoid_native)".into()))
    }

    pub fn get(_: &str, _: &str) -> Result<Option<Vec<u8>>> {
        none()
    }

    pub fn has(_: &str, _: &str) -> Result<bool> {
        none()
    }

    pub fn set(_: &str, _: &str, _: &[u8]) -> Result<()> {
        none()
    }

    pub fn delete(_: &str, _: &str) -> Result<()> {
        none()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The real key store of this computer – run by hand with `KERNOID_TEST_KEY_STORE=1` (macOS may ask to allow it).
    /// It leaves nothing behind.
    #[test]
    fn the_key_store() {
        if std::env::var_os("KERNOID_TEST_KEY_STORE").is_none() {
            return;
        }
        let (service, account) = ("kernoid-crypt test", "test@kernoid.invalid");
        set(service, account, b"one").unwrap();
        assert_eq!(get(service, account).unwrap().as_deref(), Some(b"one".as_slice()));
        assert!(has(service, account).unwrap() && !has(service, "nobody@kernoid.invalid").unwrap());
        set(service, account, b"two").unwrap();
        assert_eq!(get(service, account).unwrap().as_deref(), Some(b"two".as_slice()));
        assert_eq!(get(service, "nobody@kernoid.invalid").unwrap(), None);
        delete(service, account).unwrap();
        assert_eq!(get(service, account).unwrap(), None);
        assert!(!has(service, account).unwrap());
        delete(service, account).unwrap();
    }
}
