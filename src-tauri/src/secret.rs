//! Bảo vệ chuỗi bí mật (khóa license) bằng Windows DPAPI: chỉ đúng tài khoản Windows này giải mã được.
//! Định dạng lưu: `dpapi:<hex>`. Chuỗi cũ không có tiền tố (văn bản thường) vẫn đọc được và được mã hóa ở lần lưu kế tiếp.
use anyhow::{anyhow, bail, Result};
use windows_sys::Win32::Foundation::LocalFree;
use windows_sys::Win32::Security::Cryptography::{CryptProtectData, CryptUnprotectData, CRYPT_INTEGER_BLOB};

const PREFIX: &str = "dpapi:";

fn blob(data: &[u8]) -> CRYPT_INTEGER_BLOB {
    CRYPT_INTEGER_BLOB { cbData: data.len() as u32, pbData: data.as_ptr() as *mut u8 }
}

fn take(out: CRYPT_INTEGER_BLOB) -> Vec<u8> {
    // SAFETY: DPAPI cấp phát vùng nhớ `cbData` byte bằng LocalAlloc; sao chép rồi giải phóng.
    unsafe {
        let bytes = std::slice::from_raw_parts(out.pbData, out.cbData as usize).to_vec();
        LocalFree(out.pbData as *mut core::ffi::c_void);
        bytes
    }
}

pub fn is_protected(value: &str) -> bool { value.starts_with(PREFIX) }

/// Mã hóa; chuỗi rỗng hoặc đã mã hóa thì giữ nguyên.
pub fn protect(plain: &str) -> Result<String> {
    if plain.is_empty() || is_protected(plain) { return Ok(plain.to_string()); }
    let input = blob(plain.as_bytes());
    let mut output = CRYPT_INTEGER_BLOB { cbData: 0, pbData: std::ptr::null_mut() };
    // SAFETY: con trỏ hợp lệ trong suốt lời gọi; các tham số tùy chọn để null.
    let ok = unsafe { CryptProtectData(&input, std::ptr::null(), std::ptr::null(), std::ptr::null(), std::ptr::null(), 0, &mut output) };
    if ok == 0 { bail!("Windows không mã hóa được dữ liệu bí mật."); }
    Ok(format!("{PREFIX}{}", hex::encode(take(output))))
}

/// Giải mã; chuỗi không có tiền tố được coi là văn bản thường (bản cũ).
pub fn unprotect(stored: &str) -> Result<String> {
    let Some(body) = stored.strip_prefix(PREFIX) else { return Ok(stored.to_string()) };
    let data = hex::decode(body).map_err(|_| anyhow!("Dữ liệu bí mật bị hỏng."))?;
    let input = blob(&data);
    let mut output = CRYPT_INTEGER_BLOB { cbData: 0, pbData: std::ptr::null_mut() };
    // SAFETY: như `protect`.
    let ok = unsafe { CryptUnprotectData(&input, std::ptr::null_mut(), std::ptr::null(), std::ptr::null(), std::ptr::null(), 0, &mut output) };
    if ok == 0 { bail!("Không giải mã được khóa đã lưu (khác tài khoản Windows hoặc khác máy). Nhập lại khóa trong Quy trình."); }
    String::from_utf8(take(output)).map_err(|_| anyhow!("Dữ liệu bí mật bị hỏng."))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn roundtrip() {
        let secret = "ABCD-1234-Tiếng Việt";
        let stored = protect(secret).unwrap();
        assert!(is_protected(&stored) && !stored.contains("ABCD"));
        assert_eq!(unprotect(&stored).unwrap(), secret);
        assert_eq!(protect(&stored).unwrap(), stored);
        assert_eq!(unprotect("plain").unwrap(), "plain");
        assert_eq!(protect("").unwrap(), "");
    }
    #[test]
    fn broken_data_is_error() {
        assert!(unprotect("dpapi:zz").is_err());
        assert!(unprotect("dpapi:00ff").is_err());
    }
}
