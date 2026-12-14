use aws_lc_rs::signature::{RSA_PSS_2048_8192_SHA256, UnparsedPublicKey};

pub(super) fn verify(package: &[u8], signature: &[u8]) -> bool {
    let key = include_bytes!("../../../packaging/signing/windows-update.der");
    UnparsedPublicKey::new(&RSA_PSS_2048_8192_SHA256, key)
        .verify(package, signature)
        .is_ok()
}
