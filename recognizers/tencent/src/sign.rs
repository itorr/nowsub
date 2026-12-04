//! 腾讯云 API 3.0 的 TC3-HMAC-SHA256 签名。
//!
//! 规范请求串固定为 POST `/`，签入 content-type、host、x-tc-action 三个头，
//! 与官方示例一致。请求体必须与签名时完全相同。

use hmac::{Hmac, Mac};
use sha2::{Digest, Sha256};

type HmacSha256 = Hmac<Sha256>;

pub struct Request<'a> {
    pub secret_id: &'a str,
    pub secret_key: &'a str,
    pub timestamp: u64,
    pub service: &'a str,
    pub host: &'a str,
    /// 小写的 Action 值，参与签名。
    pub action: &'a str,
    pub content_type: &'a str,
    pub payload: &'a [u8],
}

pub fn authorization(request: &Request<'_>) -> String {
    let date = utc_date(request.timestamp);
    let canonical_headers = format!(
        "content-type:{}\nhost:{}\nx-tc-action:{}\n",
        request.content_type, request.host, request.action
    );
    let signed_headers = "content-type;host;x-tc-action";
    let canonical_request = format!(
        "POST\n/\n\n{canonical_headers}\n{signed_headers}\n{}",
        hex(Sha256::digest(request.payload))
    );
    let scope = format!("{date}/{}/tc3_request", request.service);
    let string_to_sign = format!(
        "TC3-HMAC-SHA256\n{}\n{scope}\n{}",
        request.timestamp,
        hex(Sha256::digest(canonical_request.as_bytes()))
    );

    let secret_date = hmac(format!("TC3{}", request.secret_key).as_bytes(), date.as_bytes());
    let secret_service = hmac(&secret_date, request.service.as_bytes());
    let secret_signing = hmac(&secret_service, b"tc3_request");
    let signature = hex(hmac(&secret_signing, string_to_sign.as_bytes()));

    format!(
        "TC3-HMAC-SHA256 Credential={}/{scope}, SignedHeaders={signed_headers}, Signature={signature}",
        request.secret_id
    )
}

/// UNIX 秒对应的 UTC 日期，格式 `YYYY-MM-DD`。
fn utc_date(timestamp: u64) -> String {
    // Howard Hinnant 的 civil_from_days：以 1970-01-01 为纪元。
    let days = (timestamp / 86_400) as i64;
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let year = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = if month <= 2 { year + 1 } else { year };
    format!("{year:04}-{month:02}-{day:02}")
}

fn hmac(key: &[u8], data: &[u8]) -> [u8; 32] {
    let mut mac = HmacSha256::new_from_slice(key).expect("HMAC 接受任意长度密钥");
    mac.update(data);
    mac.finalize().into_bytes().into()
}

fn hex(bytes: impl AsRef<[u8]>) -> String {
    bytes.as_ref().iter().map(|byte| format!("{byte:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn utc_date_uses_the_utc_day() {
        assert_eq!(utc_date(0), "1970-01-01");
        assert_eq!(utc_date(1_551_113_065), "2019-02-25");
        assert_eq!(utc_date(1_735_689_599), "2024-12-31");
        assert_eq!(utc_date(1_735_689_600), "2025-01-01");
    }

    #[test]
    fn signature_is_stable() {
        // 由独立的 Python 实现按同一算法生成，防止签名逻辑被误改。
        let payload = br#"{"EngSerViceType":"16k_zh","SourceType":1,"VoiceFormat":"pcm","Data":"AAAA","DataLen":4,"ConvertNumMode":1}"#;
        let authorization = authorization(&Request {
            secret_id: "AKIDEXAMPLE",
            secret_key: "SECRETEXAMPLE",
            timestamp: 1_551_113_065,
            service: "asr",
            host: "asr.tencentcloudapi.com",
            action: "sentencerecognition",
            content_type: "application/json; charset=utf-8",
            payload,
        });
        assert_eq!(
            authorization,
            "TC3-HMAC-SHA256 Credential=AKIDEXAMPLE/2019-02-25/asr/tc3_request, \
             SignedHeaders=content-type;host;x-tc-action, \
             Signature=1591b39266b2d12237b7bd31a54764ea1730fe64d04a004fbabe18a992ab00cc"
        );
    }
}
