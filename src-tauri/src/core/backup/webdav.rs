use crate::core::backup::{
    build_http_client, is_loopback_host, is_safe_file_name, read_response_limited,
};
use crate::t;
use reqwest::{Method, StatusCode};
use url::Url;

const PROPFIND_BODY: &str = r#"<?xml version="1.0" encoding="utf-8"?>
<D:propfind xmlns:D="DAV:"><D:prop><D:resourcetype/></D:prop></D:propfind>"#;

/// Minimal WebDAV client: PUT / GET / DELETE / MKCOL / PROPFIND only.
/// Snapshot objects are immutable, so no conditional-write coordination is needed.
pub struct WebDavClient {
    client: reqwest::Client,
    base: Url,
    username: String,
    password: String,
    remote_segments: Vec<String>,
}

impl WebDavClient {
    pub fn new(
        server_url: &str,
        username: &str,
        password: &str,
        remote_path: &str,
    ) -> Result<Self, String> {
        let trimmed = server_url.trim();
        if trimmed.is_empty() {
            return Err(t!("backup.webdav.fillWebdavUrl"));
        }
        let mut base =
            Url::parse(trimmed).map_err(|_| t!("backup.webdav.webdavInvalidServerUrl"))?;
        match base.scheme() {
            "https" => {}
            "http" => {
                if !is_loopback_host(&base) {
                    return Err(t!("backup.webdav.webdavUrlHttpsOnly"));
                }
            }
            _ => return Err(t!("backup.webdav.webdavServerUrlScheme")),
        }
        if !base.username().is_empty() || base.password().is_some() {
            return Err(t!("backup.webdav.webdavUrlHasCredentials"));
        }
        if base.query().is_some() || base.fragment().is_some() {
            return Err(t!("backup.webdav.webdavUrlQueryOrFragment"));
        }
        if !base.path().ends_with('/') {
            base.path_segments_mut()
                .map_err(|_| t!("backup.webdav.webdavInvalidUrl"))?
                .push("");
        }
        let remote_segments = parse_remote_segments(remote_path)?;
        let client = build_http_client("WebDAV")?;
        Ok(Self {
            client,
            base,
            username: username.to_string(),
            password: password.to_string(),
            remote_segments,
        })
    }

    fn request(&self, method: Method, url: Url) -> reqwest::RequestBuilder {
        let mut builder = self.client.request(method, url);
        if !self.username.is_empty() || !self.password.is_empty() {
            builder = builder.basic_auth(&self.username, Some(&self.password));
        }
        builder
    }

    fn build_remote_url(
        &self,
        directory_depth: usize,
        file_name: Option<&str>,
    ) -> Result<Url, String> {
        let mut url = self.base.clone();
        {
            let mut segments = url
                .path_segments_mut()
                .map_err(|_| t!("backup.webdav.webdavInvalidUrl"))?;
            segments.pop_if_empty();
            for segment in &self.remote_segments[..directory_depth] {
                segments.push(segment);
            }
            if let Some(file_name) = file_name {
                segments.push(file_name);
            } else {
                segments.push("");
            }
        }
        Ok(url)
    }

    fn remote_collection_url(&self) -> Result<Url, String> {
        self.build_remote_url(self.remote_segments.len(), None)
    }

    fn remote_file_url(&self, file_name: &str) -> Result<Url, String> {
        if !is_safe_file_name(file_name) {
            return Err(t!("backup.folder.backupInvalidFileName"));
        }
        self.build_remote_url(self.remote_segments.len(), Some(file_name))
    }

    fn status_error(status: StatusCode, action: &str) -> String {
        match status.as_u16() {
            401 => t!("backup.webdav.webdavAuthFailed"),
            403 => t!("backup.webdav.webdavAccessDenied"),
            404 => t!("backup.webdav.webdavActionNotFound", action = action),
            405 => t!("backup.webdav.webdavActionNotAllowed", action = action),
            507 => t!("backup.webdav.webdavActionStorageFull", action = action),
            code => t!(
                "backup.webdav.webdavActionHttpError",
                action = action,
                code = code
            ),
        }
    }

    pub async fn test_connection(&self) -> Result<(), String> {
        let url = self.base.clone();
        let response = self
            .request(propfind_method(), url)
            .header("Depth", "0")
            .header(
                reqwest::header::CONTENT_TYPE,
                "application/xml; charset=utf-8",
            )
            .body(PROPFIND_BODY)
            .send()
            .await
            .map_err(|e| t!("backup.webdav.connectWebdavFailed", e = e))?;
        let status = response.status();
        if status == StatusCode::MULTI_STATUS || status.is_success() {
            Ok(())
        } else {
            Err(Self::status_error(status, &t!("backup.s3.connectionTest")))
        }
    }

    pub async fn ensure_remote_dir(&self) -> Result<(), String> {
        for index in 1..=self.remote_segments.len() {
            let url = self.build_remote_url(index, None)?;
            let response = self
                .request(
                    Method::from_bytes(b"MKCOL").expect("valid HTTP method"),
                    url,
                )
                .send()
                .await
                .map_err(|e| t!("backup.webdav.createWebdavFolderFailed", e = e))?;
            let status = response.status();
            if !(status == StatusCode::CREATED
                || status == StatusCode::OK
                || status == StatusCode::NO_CONTENT
                || status == StatusCode::METHOD_NOT_ALLOWED)
            {
                return Err(Self::status_error(
                    status,
                    &t!("backup.webdav.creatingBackupFolder"),
                ));
            }
        }
        Ok(())
    }

    pub async fn list_files(&self) -> Result<Vec<String>, String> {
        let url = self.remote_collection_url()?;
        let response = self
            .request(propfind_method(), url)
            .header("Depth", "1")
            .header(
                reqwest::header::CONTENT_TYPE,
                "application/xml; charset=utf-8",
            )
            .body(PROPFIND_BODY)
            .send()
            .await
            .map_err(|e| t!("backup.webdav.readWebdavFolderFailed", e = e))?;
        let status = response.status();
        if status == StatusCode::NOT_FOUND {
            return Ok(Vec::new());
        }
        if status != StatusCode::MULTI_STATUS && !status.is_success() {
            return Err(Self::status_error(
                status,
                &t!("backup.s3.readingBackupFolder"),
            ));
        }
        let body = response
            .text()
            .await
            .map_err(|e| t!("backup.webdav.readWebdavFolderResponseFailed", e = e))?;
        let hrefs = parse_propfind_hrefs(&body)?;
        Ok(hrefs
            .iter()
            .filter_map(|href| file_name_from_href(href))
            .collect())
    }

    pub async fn put_file(&self, file_name: &str, bytes: Vec<u8>) -> Result<(), String> {
        let url = self.remote_file_url(file_name)?;
        let response = self
            .request(Method::PUT, url)
            .header(reqwest::header::CONTENT_TYPE, "application/octet-stream")
            .body(bytes)
            .send()
            .await
            .map_err(|e| t!("backup.webdav.uploadBackupFailed", e = e))?;
        let status = response.status();
        if status.is_success() {
            Ok(())
        } else {
            Err(Self::status_error(status, &t!("backup.s3.uploadingBackup")))
        }
    }

    pub async fn get_file(&self, file_name: &str, max_bytes: usize) -> Result<Vec<u8>, String> {
        let url = self.remote_file_url(file_name)?;
        let response = self
            .request(Method::GET, url)
            .send()
            .await
            .map_err(|e| t!("backup.webdav.downloadBackupFailed", e = e))?;
        let status = response.status();
        if !status.is_success() {
            return Err(Self::status_error(
                status,
                &t!("backup.s3.downloadingBackup"),
            ));
        }
        read_response_limited(response, max_bytes).await
    }

    pub async fn delete_file(&self, file_name: &str) -> Result<(), String> {
        let url = self.remote_file_url(file_name)?;
        let response = self
            .request(Method::DELETE, url)
            .send()
            .await
            .map_err(|e| t!("backup.folder.deleteOldBackupsError", e = e))?;
        let status = response.status();
        if status.is_success() || status == StatusCode::NOT_FOUND {
            Ok(())
        } else {
            Err(Self::status_error(
                status,
                &t!("backup.s3.deletingOldBackups"),
            ))
        }
    }
}

#[async_trait::async_trait]
impl crate::core::backup::BackupStore for WebDavClient {
    async fn probe(&self) -> Result<(), String> {
        self.test_connection().await
    }

    async fn list(&self) -> Result<Vec<String>, String> {
        self.list_files().await
    }

    async fn put(&self, name: &str, bytes: &[u8]) -> Result<(), String> {
        self.ensure_remote_dir().await?;
        self.put_file(name, bytes.to_vec()).await
    }

    async fn get(&self, name: &str, max_bytes: usize) -> Result<Vec<u8>, String> {
        self.get_file(name, max_bytes).await
    }

    async fn delete(&self, name: &str) -> Result<(), String> {
        self.delete_file(name).await
    }
}

pub fn propfind_method() -> Method {
    Method::from_bytes(b"PROPFIND").expect("valid HTTP method")
}

pub(crate) fn parse_remote_segments(remote_path: &str) -> Result<Vec<String>, String> {
    let mut segments = Vec::new();
    for raw in remote_path.trim().split('/') {
        let segment = raw.trim();
        if segment.is_empty() {
            continue;
        }
        if segment == "." || segment == ".." || segment.contains('\\') {
            return Err(t!("backup.webdav.remotePathInvalidSegment"));
        }
        if segment.chars().count() > 200 {
            return Err(t!("backup.webdav.remotePathDirNameTooLong"));
        }
        segments.push(segment.to_string());
    }
    if segments.len() > 32 {
        return Err(t!("backup.webdav.remotePathTooDeep"));
    }
    Ok(segments)
}

/// Extract href values from a WebDAV `multistatus` response.
pub fn parse_propfind_hrefs(xml: &str) -> Result<Vec<String>, String> {
    use quick_xml::events::Event;
    let mut reader = quick_xml::Reader::from_str(xml);
    let mut hrefs = Vec::new();
    let mut in_href = false;
    let mut current = String::new();
    loop {
        match reader.read_event() {
            Ok(Event::Start(element)) if element.local_name().as_ref() == "href" => {
                in_href = true;
                current.clear();
            }
            Ok(Event::Text(text)) if in_href => {
                current.push_str(&text);
            }
            Ok(Event::CData(data)) if in_href => {
                current.push_str(data.as_ref());
            }
            Ok(Event::End(element)) if element.local_name().as_ref() == "href" => {
                in_href = false;
                let value = current.trim();
                if !value.is_empty() {
                    hrefs.push(value.to_string());
                }
            }
            Ok(Event::Eof) => break,
            Err(err) => return Err(t!("backup.webdav.parseWebdavXmlFailed", err = err)),
            _ => {}
        }
    }
    Ok(hrefs)
}

fn file_name_from_href(href: &str) -> Option<String> {
    let trimmed = href.trim_end_matches('/');
    let name = trimmed.rsplit('/').next()?.trim();
    if name.is_empty() || name.contains('%') {
        return None;
    }
    Some(name.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_credentials_in_url() {
        assert!(WebDavClient::new("https://user:pass@example.com/dav/", "u", "p", "").is_err());
        assert!(WebDavClient::new("http://[::1]:8080/dav/", "u", "p", "").is_ok());
    }

    #[test]
    fn rejects_parent_segments_in_remote_path() {
        assert!(WebDavClient::new("https://example.com/dav/", "u", "p", "a/../b").is_err());
        assert!(WebDavClient::new("https://example.com/dav/", "u", "p", "a/b").is_ok());
    }

    #[test]
    fn parses_hrefs_from_multistatus() {
        let xml = r#"<?xml version="1.0"?>
<D:multistatus xmlns:D="DAV:">
  <D:response><D:href>/dav/backup/</D:href></D:response>
  <D:response><D:href>/dav/backup/vanta-backup_abc_20260101T000000Z_rev1.json</D:href></D:response>
  <D:response><D:href>https://example.com/dav/backup/other.txt</D:href></D:response>
</D:multistatus>"#;
        let hrefs = parse_propfind_hrefs(xml).expect("valid multistatus xml");
        assert_eq!(hrefs.len(), 3);
        assert_eq!(
            file_name_from_href(&hrefs[1]).as_deref(),
            Some("vanta-backup_abc_20260101T000000Z_rev1.json")
        );
        assert!(parse_propfind_hrefs("<D:multistatus><D:href>/a</D:bad>").is_err());
    }

    #[test]
    fn rejects_unsafe_snapshot_file_name() {
        use crate::core::backup::is_safe_file_name;
        assert!(!is_safe_file_name("../x.json"));
        assert!(is_safe_file_name(
            "vanta-backup_abc_20260101T000000Z_rev1.json"
        ));
    }
}
