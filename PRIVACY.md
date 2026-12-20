# Privacy Policy

Vanta is a local desktop client for the Mihomo proxy core. This policy explains what
data Vanta handles and how.

## Data we collect

Vanta does **not** operate any backend service, does **not** collect telemetry, and
does **not** send analytics or crash reports anywhere. All configuration, profiles,
overrides and logs stay on your device.

## Google Drive backup (optional)

If you enable the optional Google Drive backup channel:

- Vanta requests the `https://www.googleapis.com/auth/drive.file` scope, which only
  allows access to files and folders that **Vanta itself creates** in your Google
  Drive.
- The OAuth refresh token and any custom OAuth client secret you provide are stored
  locally in your operating system keychain (or the local app data directory when no
  keychain is available). They are never sent anywhere except Google's OAuth token
  endpoint.
- Backup snapshots (your Vanta profiles, overrides and settings) are uploaded
  directly from your device to your own Google Drive folder using the Google Drive
  REST API. They do not pass through any Vanta-operated server.
- Vanta does not read, list or transmit any other files in your Google Drive.

You can revoke Vanta's access at any time from your Google Account permissions page
(https://myaccount.google.com/permissions), and remove the stored token by
disconnecting the channel or deleting the app data.

## Other backup channels

WebDAV, S3-compatible storage and local folder backups connect directly from your
device to the endpoint you configure. Credentials are stored in your operating
system keychain and are only sent to that endpoint.

## Network requests

Vanta downloads the Mihomo core binary, Geo databases, application updates and
(optionally) remote proxy profiles from their upstream sources, and — when you turn
on an update/check action — queries the endpoints you configure. No usage data is
attached to these requests.

## Contact

Questions about this policy: open an issue at
https://github.com/solarisbytes/vanta/issues
