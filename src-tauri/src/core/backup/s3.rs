use crate::core::backup::config::{AddressingStyle, BackendConfig};
use crate::core::backup::{
    build_http_client, is_safe_file_name, read_response_limited, BackupStore,
};
use crate::t;
use async_trait::async_trait;
use chrono::Utc;
use hmac::{Hmac, KeyInit, Mac};
use reqwest::{Method, StatusCode};
use sha2::{Digest, Sha256};
use std::path::Path;
use url::Url;

const MAX_LIST_PAGES: usize = 10;
const MAX_ERROR_BODY_BYTES: usize = 256 * 1024;
const EMPTY_SHA256: &str = "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855";

pub struct S3Store {
    client: reqwest::Client,
    endpoint: Url,
    aws_default: bool,
    region: String,
    bucket: String,
    prefix: String,
    access_key_id: String,
    secret_access_key: String,
    addressing_style: AddressingStyle,
}

impl S3Store {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        endpoint: &str,
        region: &str,
        bucket: &str,
        prefix: &str,
        access_key_id: &str,
        secret_access_key: &str,
        addressing_style: AddressingStyle,
    ) -> Result<Self, String> {
        let endpoint = endpoint.trim().trim_end_matches('/');
        let region = region.trim();
        let bucket = bucket.trim();
        let access_key_id = access_key_id.trim();
        let prefix = prefix.trim().trim_matches('/');
        let backend = BackendConfig::S3 {
            endpoint: endpoint.to_string(),
            region: region.to_string(),
            bucket: bucket.to_string(),
            prefix: prefix.to_string(),
            access_key_id: access_key_id.to_string(),
            addressing_style,
        };
        backend.validate(Path::new(""))?;
        if region.is_empty() {
            return Err(t!("backup.s3.saveS3RegionFirst"));
        }
        if bucket.is_empty() {
            return Err(t!("backup.s3.saveS3BucketFirst"));
        }
        if access_key_id.is_empty() {
            return Err(t!("backup.s3.saveS3AccessKeyFirst"));
        }
        if secret_access_key.is_empty() {
            return Err(t!("backup.common.saveS3SecretKeyFirst"));
        }
        let aws_default = endpoint.is_empty();
        let endpoint = if aws_default {
            Url::parse(&format!("https://s3.{region}.amazonaws.com"))
                .map_err(|_| t!("backup.config.s3InvalidRegion"))?
        } else {
            Url::parse(endpoint).map_err(|_| t!("backup.config.s3InvalidEndpoint"))?
        };
        let client = build_http_client("S3")?;
        Ok(Self {
            client,
            endpoint,
            aws_default,
            region: region.to_string(),
            bucket: bucket.to_string(),
            prefix: prefix.to_string(),
            access_key_id: access_key_id.to_string(),
            secret_access_key: secret_access_key.to_string(),
            addressing_style,
        })
    }

    pub fn object_key(&self, name: &str) -> String {
        if self.prefix.is_empty() {
            name.to_string()
        } else {
            format!("{}/{}", self.prefix, name)
        }
    }

    fn effective_style(&self) -> AddressingStyle {
        match self.addressing_style {
            AddressingStyle::Auto => {
                if self.aws_default {
                    AddressingStyle::Virtual
                } else {
                    AddressingStyle::Path
                }
            }
            other => other,
        }
    }

    fn host_with_port(&self) -> Result<(String, Option<u16>), String> {
        let host = self
            .endpoint
            .host_str()
            .ok_or_else(|| t!("backup.config.s3InvalidEndpoint"))?
            .to_string();
        Ok((host, self.endpoint.port()))
    }

    fn build_url(
        &self,
        key: Option<&str>,
        query: &[(String, String)],
    ) -> Result<(Url, String), String> {
        let style = self.effective_style();
        let (host, port) = self.host_with_port()?;
        let host_header = match port {
            Some(port) => format!("{host}:{port}"),
            None => host.clone(),
        };
        let request_host = match style {
            AddressingStyle::Virtual => format!("{}.{}", self.bucket, host_header),
            _ => host_header.clone(),
        };
        let mut segments: Vec<&str> = Vec::new();
        if style == AddressingStyle::Path {
            segments.push(self.bucket.as_str());
        }
        if let Some(key) = key {
            segments.extend(key.split('/'));
        }
        let canonical_uri = if segments.is_empty() {
            "/".to_string()
        } else {
            format!(
                "/{}",
                segments
                    .iter()
                    .map(|segment| uri_encode(segment))
                    .collect::<Vec<_>>()
                    .join("/")
            )
        };
        let canonical_query = build_canonical_query(query);
        let scheme = self.endpoint.scheme();
        let mut url_str = format!("{scheme}://{request_host}{canonical_uri}");
        if !canonical_query.is_empty() {
            url_str.push('?');
            url_str.push_str(&canonical_query);
        }
        let url = Url::parse(&url_str).map_err(|_| t!("backup.s3.buildS3RequestUrlFailed"))?;
        Ok((url, request_host))
    }

    async fn send_signed(
        &self,
        method: Method,
        url: Url,
        host_header: &str,
        payload_hash: &str,
        body: Option<Vec<u8>>,
    ) -> Result<reqwest::Response, String> {
        let amz_date = Utc::now().format("%Y%m%dT%H%M%SZ").to_string();
        let headers = vec![
            ("host".to_string(), host_header.to_string()),
            ("x-amz-content-sha256".to_string(), payload_hash.to_string()),
            ("x-amz-date".to_string(), amz_date.clone()),
        ];
        let signed = sign_request(&SigV4Request {
            method: method.as_str(),
            canonical_uri: url.path(),
            canonical_query: url.query().unwrap_or(""),
            headers: &headers,
            payload_hash,
            amz_date: &amz_date,
            region: &self.region,
            service: "s3",
            access_key_id: &self.access_key_id,
            secret_access_key: &self.secret_access_key,
        });
        let mut builder = self
            .client
            .request(method, url)
            .header("x-amz-content-sha256", payload_hash)
            .header("x-amz-date", amz_date)
            .header("authorization", signed.authorization);
        if let Some(bytes) = body {
            builder = builder.body(bytes);
        }
        builder
            .send()
            .await
            .map_err(|e| t!("backup.s3.connectS3Failed", e = e))
    }
}

async fn response_error(action: &str, response: reqwest::Response) -> String {
    let status = response.status();
    let body = read_limited_text(response, MAX_ERROR_BODY_BYTES, action)
        .await
        .unwrap_or_default();
    let (code, message) = parse_s3_error(&body);
    describe_s3_error(code.as_deref(), message.as_deref(), status, action)
}

#[async_trait]
impl BackupStore for S3Store {
    async fn probe(&self) -> Result<(), String> {
        let (url, host) = self.build_url(None, &[])?;
        let response = self
            .send_signed(Method::HEAD, url, &host, EMPTY_SHA256, None)
            .await?;
        let status = response.status();
        if status.is_success() {
            Ok(())
        } else {
            Err(response_error(&t!("backup.s3.connectionTest"), response).await)
        }
    }

    async fn list(&self) -> Result<Vec<String>, String> {
        let prefix_param = if self.prefix.is_empty() {
            String::new()
        } else {
            format!("{}/", self.prefix)
        };
        let mut names = Vec::new();
        let mut continuation: Option<String> = None;
        for page in 0..MAX_LIST_PAGES {
            let mut query = vec![
                ("list-type".to_string(), "2".to_string()),
                ("delimiter".to_string(), "/".to_string()),
            ];
            if !prefix_param.is_empty() {
                query.push(("prefix".to_string(), prefix_param.clone()));
            }
            if let Some(token) = &continuation {
                query.push(("continuation-token".to_string(), token.clone()));
            }
            let (url, host) = self.build_url(None, &query)?;
            let response = self
                .send_signed(Method::GET, url, &host, EMPTY_SHA256, None)
                .await?;
            let status = response.status();
            if !status.is_success() {
                return Err(response_error(&t!("backup.s3.readingBackupFolder"), response).await);
            }
            let body =
                read_limited_text(response, 8 * 1024 * 1024, &t!("backup.s3.readS3ListFailed"))
                    .await?;
            let parsed = parse_list_objects_response(&body)?;
            for key in parsed.keys {
                let stripped = if prefix_param.is_empty() {
                    key.as_str()
                } else {
                    match key.strip_prefix(&prefix_param) {
                        Some(rest) => rest,
                        None => continue,
                    }
                };
                if stripped.is_empty() || stripped.contains('/') {
                    continue;
                }
                if is_safe_file_name(stripped) {
                    names.push(stripped.to_string());
                }
            }
            if !parsed.is_truncated {
                return Ok(names);
            }
            if page + 1 >= MAX_LIST_PAGES {
                return Err(t!("backup.s3.s3ListPaginationLimit"));
            }
            match parsed.next_token {
                Some(token) if !token.is_empty() => continuation = Some(token),
                _ => return Err(t!("backup.s3.s3MissingPaginationToken")),
            }
        }
        Ok(names)
    }

    async fn put(&self, name: &str, bytes: &[u8]) -> Result<(), String> {
        if !is_safe_file_name(name) {
            return Err(t!("backup.folder.backupInvalidFileName"));
        }
        let key = self.object_key(name);
        let (url, host) = self.build_url(Some(&key), &[])?;
        let payload_hash = sha256_hex(bytes);
        let response = self
            .send_signed(Method::PUT, url, &host, &payload_hash, Some(bytes.to_vec()))
            .await?;
        let status = response.status();
        if status.is_success() {
            Ok(())
        } else {
            Err(response_error(&t!("backup.s3.uploadingBackup"), response).await)
        }
    }

    async fn get(&self, name: &str, max_bytes: usize) -> Result<Vec<u8>, String> {
        if !is_safe_file_name(name) {
            return Err(t!("backup.folder.backupInvalidFileName"));
        }
        let key = self.object_key(name);
        let (url, host) = self.build_url(Some(&key), &[])?;
        let response = self
            .send_signed(Method::GET, url, &host, EMPTY_SHA256, None)
            .await?;
        let status = response.status();
        if !status.is_success() {
            return Err(response_error(&t!("backup.s3.downloadingBackup"), response).await);
        }
        read_response_limited(response, max_bytes).await
    }

    async fn delete(&self, name: &str) -> Result<(), String> {
        if !is_safe_file_name(name) {
            return Err(t!("backup.folder.backupInvalidFileName"));
        }
        let key = self.object_key(name);
        let (url, host) = self.build_url(Some(&key), &[])?;
        let response = self
            .send_signed(Method::DELETE, url, &host, EMPTY_SHA256, None)
            .await?;
        let status = response.status();
        if status.is_success() || status == StatusCode::NOT_FOUND {
            Ok(())
        } else {
            Err(response_error(&t!("backup.s3.deletingOldBackups"), response).await)
        }
    }
}

pub fn sha256_hex(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    hex::encode(digest)
}

/// RFC 3986 strict percent-encoding for a single path segment or query component.
pub fn uri_encode(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for byte in input.as_bytes() {
        let value = *byte;
        if value.is_ascii_alphanumeric() || matches!(value, b'-' | b'_' | b'.' | b'~') {
            out.push(value as char);
        } else {
            out.push_str(&format!("%{value:02X}"));
        }
    }
    out
}

fn build_canonical_query(query: &[(String, String)]) -> String {
    let mut pairs: Vec<(String, String)> = query
        .iter()
        .map(|(key, value)| (uri_encode(key), uri_encode(value)))
        .collect();
    pairs.sort();
    pairs
        .into_iter()
        .map(|(key, value)| format!("{key}={value}"))
        .collect::<Vec<_>>()
        .join("&")
}

fn hmac_sha256(key: &[u8], data: &[u8]) -> Vec<u8> {
    let mut mac = Hmac::<Sha256>::new_from_slice(key).expect("HMAC accepts any key size");
    mac.update(data);
    mac.finalize().into_bytes().to_vec()
}

fn derive_signing_key(secret: &str, date: &str, region: &str, service: &str) -> Vec<u8> {
    let k_date = hmac_sha256(format!("AWS4{secret}").as_bytes(), date.as_bytes());
    let k_region = hmac_sha256(&k_date, region.as_bytes());
    let k_service = hmac_sha256(&k_region, service.as_bytes());
    hmac_sha256(&k_service, b"aws4_request")
}

pub struct SigV4Request<'a> {
    pub method: &'a str,
    pub canonical_uri: &'a str,
    pub canonical_query: &'a str,
    pub headers: &'a [(String, String)],
    pub payload_hash: &'a str,
    pub amz_date: &'a str,
    pub region: &'a str,
    pub service: &'a str,
    pub access_key_id: &'a str,
    pub secret_access_key: &'a str,
}

#[allow(dead_code)]
pub struct SigV4Output {
    pub canonical_request: String,
    pub string_to_sign: String,
    pub signature: String,
    pub authorization: String,
}

pub fn sign_request(request: &SigV4Request<'_>) -> SigV4Output {
    let mut headers: Vec<(String, String)> = request
        .headers
        .iter()
        .map(|(name, value)| (name.to_ascii_lowercase(), value.trim().to_string()))
        .collect();
    headers.sort_by(|left, right| left.0.cmp(&right.0));
    let canonical_headers = headers
        .iter()
        .map(|(name, value)| format!("{name}:{value}\n"))
        .collect::<String>();
    let signed_headers = headers
        .iter()
        .map(|(name, _)| name.as_str())
        .collect::<Vec<_>>()
        .join(";");
    let canonical_uri = if request.canonical_uri.is_empty() {
        "/"
    } else {
        request.canonical_uri
    };
    let canonical_request = format!(
        "{}\n{}\n{}\n{}\n{}\n{}",
        request.method,
        canonical_uri,
        request.canonical_query,
        canonical_headers,
        signed_headers,
        request.payload_hash
    );
    let date = &request.amz_date[..8.min(request.amz_date.len())];
    let scope = format!("{date}/{}/{}/aws4_request", request.region, request.service);
    let canonical_hash = sha256_hex(canonical_request.as_bytes());
    let string_to_sign = format!(
        "AWS4-HMAC-SHA256\n{}\n{}\n{}",
        request.amz_date, scope, canonical_hash
    );
    let signing_key = derive_signing_key(
        request.secret_access_key,
        date,
        request.region,
        request.service,
    );
    let signature = hex::encode(hmac_sha256(&signing_key, string_to_sign.as_bytes()));
    let authorization = format!(
        "AWS4-HMAC-SHA256 Credential={}/{},SignedHeaders={},Signature={}",
        request.access_key_id, scope, signed_headers, signature
    );
    SigV4Output {
        canonical_request,
        string_to_sign,
        signature,
        authorization,
    }
}

pub fn describe_s3_error(
    code: Option<&str>,
    message: Option<&str>,
    status: StatusCode,
    action: &str,
) -> String {
    let mapped = match code {
        Some("InvalidAccessKeyId") => t!("backup.s3.s3InvalidAccessKeyId"),
        Some("SignatureDoesNotMatch") => {
            t!("backup.s3.s3SignatureMismatch")
        }
        Some("NoSuchBucket") => t!("backup.s3.s3BucketNotFound"),
        Some("PermanentRedirect") | Some("AuthorizationHeaderMalformed") => {
            t!("backup.s3.s3EndpointRegionMismatch")
        }
        Some("AccessDenied") => t!("backup.s3.s3AccessDenied"),
        Some("RequestTimeTooSkewed") => t!("backup.s3.s3ClockSkew"),
        Some("NoSuchKey") => t!("backup.s3.s3ObjectNotFound"),
        Some(other) => {
            let detail = message.unwrap_or("").trim();
            if detail.is_empty() {
                t!("backup.s3.s3Returned", other = other)
            } else {
                t!(
                    "backup.s3.s3ReturnedWithDetail",
                    other = other,
                    detail = detail
                )
            }
        }
        None => match status.as_u16() {
            301 => t!("backup.s3.s3EndpointRegionMismatch"),
            403 => t!("backup.s3.s3AccessDenied"),
            404 => t!("backup.s3.s3ObjectOrBucketNotFound"),
            code => t!("backup.s3.s3HttpError", code = code),
        },
    };
    t!(
        "backup.s3.webdavActionFailed",
        action = action,
        mapped = mapped
    )
}

fn parse_s3_error(xml: &str) -> (Option<String>, Option<String>) {
    let mut code = None;
    let mut message = None;
    let mut reader = quick_xml::Reader::from_str(xml);
    let mut capture: Option<&'static str> = None;
    let mut current = String::new();
    loop {
        match reader.read_event() {
            Ok(quick_xml::events::Event::Start(element)) => {
                let name = element.local_name();
                match name.as_ref() {
                    "Code" => {
                        capture = Some("code");
                        current.clear();
                    }
                    "Message" => {
                        capture = Some("message");
                        current.clear();
                    }
                    _ => {}
                }
            }
            Ok(quick_xml::events::Event::Text(text)) if capture.is_some() => {
                current.push_str(&text);
            }
            Ok(quick_xml::events::Event::GeneralRef(entity)) if capture.is_some() => {
                append_xml_general_ref(&mut current, &entity);
            }
            Ok(quick_xml::events::Event::CData(data)) if capture.is_some() => {
                current.push_str(&data);
            }
            Ok(quick_xml::events::Event::End(element)) => {
                let name = element.local_name();
                if name.as_ref() == "Code" && capture == Some("code") {
                    code = Some(current.trim().to_string());
                    capture = None;
                } else if name.as_ref() == "Message" && capture == Some("message") {
                    message = Some(current.trim().to_string());
                    capture = None;
                }
            }
            Ok(quick_xml::events::Event::Eof) => break,
            Err(_) => break,
            _ => {}
        }
    }
    (code, message)
}

async fn read_limited_text(
    response: reqwest::Response,
    max_bytes: usize,
    label: &str,
) -> Result<String, String> {
    let buf = crate::core::read_response_bytes_limited(
        response,
        max_bytes,
        || t!("backup.s3.responseTooLarge", label = label),
        |e| t!("backup.s3.labelWithError", label = label, e = e),
    )
    .await?;
    String::from_utf8(buf).map_err(|e| t!("backup.s3.labelWithError", label = label, e = e))
}

fn append_xml_general_ref(out: &mut String, entity: &quick_xml::events::BytesRef<'_>) {
    if let Ok(Some(ch)) = entity.resolve_char_ref() {
        out.push(ch);
        return;
    }
    if let Some(resolved) = quick_xml::escape::resolve_xml_entity(entity) {
        out.push_str(resolved);
    }
}

struct ListObjectsResponse {
    keys: Vec<String>,
    is_truncated: bool,
    next_token: Option<String>,
}

fn parse_list_objects_response(xml: &str) -> Result<ListObjectsResponse, String> {
    let mut keys = Vec::new();
    let mut is_truncated = false;
    let mut next_token = None;
    let mut reader = quick_xml::Reader::from_str(xml);
    let mut in_contents = false;
    let mut capture: Option<&'static str> = None;
    let mut current = String::new();
    loop {
        match reader.read_event() {
            Ok(quick_xml::events::Event::Start(element)) => {
                let name = element.local_name();
                match name.as_ref() {
                    "Contents" => in_contents = true,
                    "Key" if in_contents => {
                        capture = Some("key");
                        current.clear();
                    }
                    "IsTruncated" => {
                        capture = Some("truncated");
                        current.clear();
                    }
                    "NextContinuationToken" => {
                        capture = Some("token");
                        current.clear();
                    }
                    _ => {}
                }
            }
            Ok(quick_xml::events::Event::Text(text)) if capture.is_some() => {
                current.push_str(&text);
            }
            Ok(quick_xml::events::Event::GeneralRef(entity)) if capture.is_some() => {
                append_xml_general_ref(&mut current, &entity);
            }
            Ok(quick_xml::events::Event::CData(data)) if capture.is_some() => {
                current.push_str(&data);
            }
            Ok(quick_xml::events::Event::End(element)) => {
                let name = element.local_name();
                if name.as_ref() == "Contents" {
                    in_contents = false;
                } else if name.as_ref() == "Key" && capture == Some("key") {
                    keys.push(current.trim().to_string());
                    capture = None;
                } else if name.as_ref() == "IsTruncated" && capture == Some("truncated") {
                    is_truncated = current.trim().eq_ignore_ascii_case("true");
                    capture = None;
                } else if name.as_ref() == "NextContinuationToken" && capture == Some("token") {
                    next_token = Some(current.trim().to_string());
                    capture = None;
                }
            }
            Ok(quick_xml::events::Event::Eof) => break,
            Err(err) => return Err(t!("backup.s3.parseS3XmlFailed", err = err)),
            _ => {}
        }
    }
    Ok(ListObjectsResponse {
        keys,
        is_truncated,
        next_token,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    async fn fake_response(body: Vec<u8>, with_content_length: bool) -> reqwest::Response {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
            .await
            .unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            let Ok((mut stream, _)) = listener.accept().await else {
                return;
            };
            let mut request = [0u8; 2048];
            let _ = stream.read(&mut request).await;
            if with_content_length {
                let head = format!(
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                let _ = stream.write_all(head.as_bytes()).await;
                let _ = stream.write_all(&body).await;
            } else {
                let _ = stream
                    .write_all(
                        b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\n",
                    )
                    .await;
                for chunk in body.chunks(32) {
                    let _ = stream
                        .write_all(format!("{:x}\r\n", chunk.len()).as_bytes())
                        .await;
                    let _ = stream.write_all(chunk).await;
                    let _ = stream.write_all(b"\r\n").await;
                }
                let _ = stream.write_all(b"0\r\n\r\n").await;
            }
        });
        reqwest::Client::new()
            .get(format!("http://{addr}/"))
            .send()
            .await
            .unwrap()
    }

    #[tokio::test]
    async fn bounds_s3_response_bodies_with_or_without_content_length() {
        for with_content_length in [true, false] {
            let response = fake_response(vec![b'x'; 256], with_content_length).await;
            let err = read_limited_text(response, 64, "S3").await.unwrap_err();
            assert!(!err.is_empty());
        }
    }

    #[tokio::test]
    async fn trims_s3_error_detail_from_an_oversized_response() {
        let response = fake_response(vec![b'x'; MAX_ERROR_BODY_BYTES + 1], false).await;
        let err = response_error("test", response).await;
        assert!(err.len() < 1024);
    }

    #[test]
    fn sigv4_matches_aws_get_object_test_vector() {
        let headers = vec![
            (
                "host".to_string(),
                "examplebucket.s3.amazonaws.com".to_string(),
            ),
            ("range".to_string(), "bytes=0-9".to_string()),
            ("x-amz-content-sha256".to_string(), EMPTY_SHA256.to_string()),
            ("x-amz-date".to_string(), "20130524T000000Z".to_string()),
        ];
        let output = sign_request(&SigV4Request {
            method: "GET",
            canonical_uri: "/test.txt",
            canonical_query: "",
            headers: &headers,
            payload_hash: EMPTY_SHA256,
            amz_date: "20130524T000000Z",
            region: "us-east-1",
            service: "s3",
            access_key_id: "AKIAIOSFODNN7EXAMPLE",
            secret_access_key: "wJalrXUtnFEMI/K7MDENG/bPxRfiCYEXAMPLEKEY",
        });
        assert_eq!(
            output.canonical_request,
            "GET\n/test.txt\n\nhost:examplebucket.s3.amazonaws.com\nrange:bytes=0-9\nx-amz-content-sha256:e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855\nx-amz-date:20130524T000000Z\n\nhost;range;x-amz-content-sha256;x-amz-date\ne3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        assert_eq!(
            output.string_to_sign,
            "AWS4-HMAC-SHA256\n20130524T000000Z\n20130524/us-east-1/s3/aws4_request\n7344ae5b7ee6c3e7e6b0fe0640412a37625d1fbfff95c48bbb2dc43964946972"
        );
        assert_eq!(
            output.signature,
            "f0e8bdb87c964420e857bd35b5d6ed310bd44f0170aba48dd91039c6036bdb41"
        );
        assert_eq!(
            output.authorization,
            "AWS4-HMAC-SHA256 Credential=AKIAIOSFODNN7EXAMPLE/20130524/us-east-1/s3/aws4_request,SignedHeaders=host;range;x-amz-content-sha256;x-amz-date,Signature=f0e8bdb87c964420e857bd35b5d6ed310bd44f0170aba48dd91039c6036bdb41"
        );
    }

    #[test]
    fn builds_path_and_virtual_style_urls_with_strict_encoding() {
        let path_store = S3Store::new(
            "https://minio.example.com:9000",
            "auto",
            "my-bucket",
            "/vanta/backups/",
            "AKIA",
            "secret",
            AddressingStyle::Auto,
        )
        .unwrap();
        assert_eq!(
            path_store.object_key("snapshot.json"),
            "vanta/backups/snapshot.json"
        );
        let (url, host) = path_store
            .build_url(Some("vanta/backups/snapshot.json"), &[])
            .unwrap();
        assert_eq!(host, "minio.example.com:9000");
        assert_eq!(
            url.as_str(),
            "https://minio.example.com:9000/my-bucket/vanta/backups/snapshot.json"
        );

        let virtual_store = S3Store::new(
            "",
            "us-east-1",
            "my-bucket",
            "vanta/backups",
            "AKIA",
            "secret",
            AddressingStyle::Auto,
        )
        .unwrap();
        let (url, host) = virtual_store
            .build_url(Some("vanta/backups/snapshot.json"), &[])
            .unwrap();
        assert_eq!(host, "my-bucket.s3.us-east-1.amazonaws.com");
        assert_eq!(
            url.as_str(),
            "https://my-bucket.s3.us-east-1.amazonaws.com/vanta/backups/snapshot.json"
        );

        let encoded = uri_encode("a b/中文+~.json");
        assert_eq!(encoded, "a%20b%2F%E4%B8%AD%E6%96%87%2B~.json");

        let forced_path = S3Store::new(
            "",
            "us-east-1",
            "my-bucket",
            "",
            "AKIA",
            "secret",
            AddressingStyle::Path,
        )
        .unwrap();
        let (url, _) = forced_path.build_url(Some("x.json"), &[]).unwrap();
        assert_eq!(
            url.as_str(),
            "https://s3.us-east-1.amazonaws.com/my-bucket/x.json"
        );

        let forced_virtual = S3Store::new(
            "https://s3.example.com",
            "auto",
            "my-bucket",
            "",
            "AKIA",
            "secret",
            AddressingStyle::Virtual,
        )
        .unwrap();
        let (url, _) = forced_virtual.build_url(None, &[]).unwrap();
        assert_eq!(url.as_str(), "https://my-bucket.s3.example.com/");
    }

    #[test]
    fn maps_s3_xml_error_codes_to_readable_messages() {
        let (code, message) = parse_s3_error(
            "<Error><Code>InvalidAccessKeyId</Code><Message>The key does not exist</Message></Error>",
        );
        assert_eq!(code.as_deref(), Some("InvalidAccessKeyId"));
        assert_eq!(message.as_deref(), Some("The key does not exist"));
        let text = describe_s3_error(
            code.as_deref(),
            message.as_deref(),
            StatusCode::FORBIDDEN,
            "上传备份",
        );
        assert!(text.contains("Access Key ID"));
        assert!(describe_s3_error(
            Some("SignatureDoesNotMatch"),
            None,
            StatusCode::FORBIDDEN,
            "上传备份"
        )
        .contains("签名"));
        assert!(describe_s3_error(
            Some("NoSuchBucket"),
            None,
            StatusCode::NOT_FOUND,
            "读取备份目录"
        )
        .contains("Bucket 不存在"));
        let unknown_code = describe_s3_error(
            Some("SlowDown"),
            Some("Please reduce your request rate"),
            StatusCode::SERVICE_UNAVAILABLE,
            "上传备份",
        );
        assert_eq!(
            unknown_code,
            "上传备份失败：S3 返回 SlowDown（Please reduce your request rate）"
        );
        let unknown_status =
            describe_s3_error(None, None, StatusCode::INTERNAL_SERVER_ERROR, "上传备份");
        assert_eq!(unknown_status, "上传备份失败：S3 服务返回 HTTP 500");
        assert!(describe_s3_error(
            Some("PermanentRedirect"),
            None,
            StatusCode::MOVED_PERMANENTLY,
            "连接测试"
        )
        .contains("Endpoint"));
        assert!(describe_s3_error(None, None, StatusCode::NOT_FOUND, "下载备份").contains("404"));
    }

    #[test]
    fn parses_list_objects_v2_response() {
        let xml = r#"<?xml version="1.0" encoding="UTF-8"?>
<ListBucketResult xmlns="http://s3.amazonaws.com/doc/2006-03-01/">
  <Name>my-bucket</Name>
  <IsTruncated>true</IsTruncated>
  <NextContinuationToken>token-2</NextContinuationToken>
  <Contents><Key>vanta/backups/a.json</Key></Contents>
  <Contents><Key>vanta/backups/b.json</Key></Contents>
  <CommonPrefixes><Prefix>vanta/backups/sub/</Prefix></CommonPrefixes>
</ListBucketResult>"#;
        let parsed = parse_list_objects_response(xml).unwrap();
        assert_eq!(
            parsed.keys,
            vec!["vanta/backups/a.json", "vanta/backups/b.json"]
        );
        assert!(parsed.is_truncated);
        assert_eq!(parsed.next_token.as_deref(), Some("token-2"));
    }
}
