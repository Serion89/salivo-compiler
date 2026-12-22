// SPDX-License-Identifier: FSL-1.1-ALv2
use crate::diagnostics::CompilerError;
use crate::registry_server::{PublishedPackageArchive, PublishedPackageMetadata};
use serde::{Deserialize, Serialize};
use std::io::{Read, Write};
use std::net::TcpStream;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SearchResultItem {
    pub name: String,
    pub latest_version: String,
    pub description: String,
    #[serde(default)]
    pub authors: Vec<String>,
    #[serde(default)]
    pub license: String,
    #[serde(default)]
    pub publisher: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReadmeInfo {
    pub name: String,
    pub version: String,
    pub filename: String,
    pub content: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SearchResultsPage {
    pub results: Vec<SearchResultItem>,
    pub total: usize,
    pub page: usize,
    pub limit: usize,
    pub total_pages: usize,
    pub offset: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HealthInfo {
    pub status: String,
    pub database: String,
    pub redis: String,
    pub storage: String,
    #[serde(default)]
    pub audit_chain: Option<String>,
    pub worker_queue: String,
    pub uptime_seconds: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StatsInfo {
    pub total_packages: usize,
    pub total_versions: usize,
    pub total_downloads: u64,
    pub active_publishers: usize,
    #[serde(default)]
    pub active_publishers_30d: Option<usize>,
    #[serde(default)]
    pub total_publishers: Option<usize>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WhoamiInfo {
    pub username: String,
    pub role: String,
    pub pubkeys: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OwnerInfo {
    pub username: String,
    pub role: String,
    #[serde(default)]
    pub added_at: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OrgMemberInfo {
    pub username: String,
    pub role: String,
    #[serde(default)]
    pub added_at: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OrgInfo {
    pub name: String,
    pub display_name: Option<String>,
    pub description: Option<String>,
    pub members: Vec<OrgMemberInfo>,
    pub created_at: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AuditLogItem {
    pub id: String,
    pub actor: String,
    pub action: String,
    pub target_type: String,
    pub target_id: String,
    pub metadata: std::collections::HashMap<String, String>,
    pub timestamp: u64,
    #[serde(default)]
    pub prev_hash: String,
    #[serde(default)]
    pub entry_hash: String,
}

pub struct RegistryHttpClient;

impl RegistryHttpClient {
    pub fn register(
        registry_url: &str,
        username: &str,
        password: &str,
        pubkey_hex: &str,
    ) -> Result<String, CompilerError> {
        let (host, port) = parse_url(registry_url)?;
        let payload = serde_json::json!({
            "username": username,
            "password": password,
            "pubkey_hex": pubkey_hex
        });
        let body = serde_json::to_vec(&payload).unwrap();

        let (status, resp_bytes) =
            send_http_request("POST", &host, port, "/api/v1/auth/register", None, &body)?;

        if !status.starts_with("201") && !status.starts_with("200") {
            let msg = String::from_utf8_lossy(&resp_bytes);
            return Err(CompilerError::IoError(std::io::Error::new(
                std::io::ErrorKind::PermissionDenied,
                format!("Registration failed ({}): {}", status, msg),
            )));
        }

        #[derive(Deserialize)]
        struct RegisterResp {
            token: String,
        }
        let resp: RegisterResp = serde_json::from_slice(&resp_bytes).map_err(|e| {
            CompilerError::IoError(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                format!("Invalid registration response: {}", e),
            ))
        })?;

        Ok(resp.token)
    }

    #[deprecated(
        note = "Roles cannot be assigned during registration; use update_user_role by an Admin instead"
    )]
    pub fn register_with_role(
        registry_url: &str,
        username: &str,
        password: &str,
        pubkey_hex: &str,
        _role: Option<&str>,
    ) -> Result<String, CompilerError> {
        Self::register(registry_url, username, password, pubkey_hex)
    }

    pub fn update_user_role(
        registry_url: &str,
        admin_token: &str,
        target_username: &str,
        new_role: &str,
    ) -> Result<(), CompilerError> {
        let (host, port) = parse_url(registry_url)?;
        let payload = serde_json::json!({
            "username": target_username,
            "role": new_role
        });
        let body = serde_json::to_vec(&payload).unwrap();

        let (status, resp_bytes) = send_http_request(
            "POST",
            &host,
            port,
            "/api/v1/admin/users/role",
            Some(admin_token),
            &body,
        )?;

        if !status.starts_with("200") {
            let msg = String::from_utf8_lossy(&resp_bytes);
            return Err(CompilerError::IoError(std::io::Error::new(
                std::io::ErrorKind::PermissionDenied,
                format!(
                    "Failed to update role for user '{}' ({}): {}",
                    target_username, status, msg
                ),
            )));
        }

        Ok(())
    }

    pub fn login(
        registry_url: &str,
        username: &str,
        password: &str,
    ) -> Result<String, CompilerError> {
        let (host, port) = parse_url(registry_url)?;
        let payload = serde_json::json!({
            "username": username,
            "password": password
        });
        let body = serde_json::to_vec(&payload).unwrap();

        let (status, resp_bytes) =
            send_http_request("POST", &host, port, "/api/v1/auth/login", None, &body)?;

        if !status.starts_with("200") {
            let msg = String::from_utf8_lossy(&resp_bytes);
            return Err(CompilerError::IoError(std::io::Error::new(
                std::io::ErrorKind::PermissionDenied,
                format!("Login failed ({}): {}", status, msg),
            )));
        }

        #[derive(Deserialize)]
        struct LoginResp {
            token: String,
        }
        let resp: LoginResp = serde_json::from_slice(&resp_bytes).map_err(|e| {
            CompilerError::IoError(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                format!("Invalid login response: {}", e),
            ))
        })?;

        Ok(resp.token)
    }

    pub fn search_paged(
        registry_url: &str,
        query: &str,
        page: usize,
        limit: usize,
    ) -> Result<SearchResultsPage, CompilerError> {
        let (host, port) = parse_url(registry_url)?;
        let path = format!("/api/v1/search?q={}&page={}&limit={}", query, page, limit);

        let (status, resp_bytes) = send_http_request("GET", &host, port, &path, None, &[])?;

        if !status.starts_with("200") {
            return Err(CompilerError::IoError(std::io::Error::new(
                std::io::ErrorKind::Other,
                format!("Search failed: {}", status),
            )));
        }

        let resp: SearchResultsPage = serde_json::from_slice(&resp_bytes).map_err(|e| {
            CompilerError::IoError(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                format!("Invalid search response: {}", e),
            ))
        })?;

        Ok(resp)
    }

    pub fn search(registry_url: &str, query: &str) -> Result<Vec<SearchResultItem>, CompilerError> {
        let paged = Self::search_paged(registry_url, query, 1, 100)?;
        Ok(paged.results)
    }

    pub fn get_package_versions(
        registry_url: &str,
        name: &str,
    ) -> Result<Vec<PublishedPackageMetadata>, CompilerError> {
        let (host, port) = parse_url(registry_url)?;
        let path = format!("/api/v1/packages/{}", name);

        let (status, resp_bytes) = send_http_request("GET", &host, port, &path, None, &[])?;

        if !status.starts_with("200") {
            return Err(CompilerError::IoError(std::io::Error::new(
                std::io::ErrorKind::NotFound,
                format!("Package '{}' not found on registry ({})", name, status),
            )));
        }

        #[derive(Deserialize)]
        struct IndexResp {
            versions: Vec<PublishedPackageMetadata>,
        }

        let resp: IndexResp = serde_json::from_slice(&resp_bytes).map_err(|e| {
            CompilerError::IoError(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                format!("Invalid package index JSON: {}", e),
            ))
        })?;

        Ok(resp.versions)
    }

    pub fn get_metadata(
        registry_url: &str,
        name: &str,
        version: &str,
    ) -> Result<PublishedPackageMetadata, CompilerError> {
        let (host, port) = parse_url(registry_url)?;
        let path = format!("/api/v1/packages/{}/{}", name, version);

        let (status, resp_bytes) = send_http_request("GET", &host, port, &path, None, &[])?;

        if !status.starts_with("200") {
            return Err(CompilerError::IoError(std::io::Error::new(
                std::io::ErrorKind::NotFound,
                format!(
                    "Package '{}' v{} not found on registry ({})",
                    name, version, status
                ),
            )));
        }

        let meta: PublishedPackageMetadata = serde_json::from_slice(&resp_bytes).map_err(|e| {
            CompilerError::IoError(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                format!("Invalid metadata JSON: {}", e),
            ))
        })?;

        Ok(meta)
    }

    pub fn get_package_readme(
        registry_url: &str,
        name: &str,
        version: &str,
    ) -> Result<ReadmeInfo, CompilerError> {
        let (host, port) = parse_url(registry_url)?;
        let path = format!("/api/v1/packages/{}/{}/readme", name, version);

        let (status, resp_bytes) = send_http_request("GET", &host, port, &path, None, &[])?;

        if !status.starts_with("200") {
            return Err(CompilerError::IoError(std::io::Error::new(
                std::io::ErrorKind::NotFound,
                format!(
                    "Documentation/README for package '{}' v{} not found ({})",
                    name, version, status
                ),
            )));
        }

        let info: ReadmeInfo = serde_json::from_slice(&resp_bytes).map_err(|e| {
            CompilerError::IoError(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                format!("Invalid documentation JSON response: {}", e),
            ))
        })?;

        Ok(info)
    }

    pub fn download_archive(
        registry_url: &str,
        name: &str,
        version: &str,
    ) -> Result<PublishedPackageArchive, CompilerError> {
        let (host, port) = parse_url(registry_url)?;
        let path = format!("/api/v1/packages/{}/{}/download", name, version);

        let (status, resp_bytes) = send_http_request("GET", &host, port, &path, None, &[])?;

        if !status.starts_with("200") {
            return Err(CompilerError::IoError(std::io::Error::new(
                std::io::ErrorKind::NotFound,
                format!(
                    "Package download failed for '{}' v{} ({})",
                    name, version, status
                ),
            )));
        }

        let archive: PublishedPackageArchive =
            serde_json::from_slice(&resp_bytes).map_err(|e| {
                CompilerError::IoError(std::io::Error::new(
                    std::io::ErrorKind::InvalidData,
                    format!("Invalid archive download JSON: {}", e),
                ))
            })?;

        Ok(archive)
    }

    pub fn publish(
        registry_url: &str,
        token: &str,
        metadata: &PublishedPackageMetadata,
        archive: &PublishedPackageArchive,
    ) -> Result<(), CompilerError> {
        let (host, port) = parse_url(registry_url)?;

        let payload = serde_json::json!({
            "metadata": metadata,
            "archive": archive
        });
        let body = serde_json::to_vec(&payload).unwrap();

        let (status, resp_bytes) = send_http_request(
            "POST",
            &host,
            port,
            "/api/v1/packages/publish",
            Some(token),
            &body,
        )?;

        if !status.starts_with("201") && !status.starts_with("200") {
            let msg = String::from_utf8_lossy(&resp_bytes);
            return Err(CompilerError::IoError(std::io::Error::new(
                std::io::ErrorKind::PermissionDenied,
                format!("Publish failed ({}): {}", status, msg),
            )));
        }

        Ok(())
    }

    pub fn yank(
        registry_url: &str,
        token: &str,
        name: &str,
        version: &str,
    ) -> Result<(), CompilerError> {
        let (host, port) = parse_url(registry_url)?;
        let path = format!("/api/v1/packages/{}/{}/yank", name, version);

        let (status, resp_bytes) = send_http_request("POST", &host, port, &path, Some(token), &[])?;

        if !status.starts_with("200") {
            let msg = String::from_utf8_lossy(&resp_bytes);
            return Err(CompilerError::IoError(std::io::Error::new(
                std::io::ErrorKind::PermissionDenied,
                format!("Yank failed ({}): {}", status, msg),
            )));
        }

        Ok(())
    }

    pub fn unyank(
        registry_url: &str,
        token: &str,
        name: &str,
        version: &str,
    ) -> Result<(), CompilerError> {
        let (host, port) = parse_url(registry_url)?;
        let path = format!("/api/v1/packages/{}/{}/unyank", name, version);

        let (status, resp_bytes) = send_http_request("POST", &host, port, &path, Some(token), &[])?;

        if !status.starts_with("200") {
            let msg = String::from_utf8_lossy(&resp_bytes);
            return Err(CompilerError::IoError(std::io::Error::new(
                std::io::ErrorKind::PermissionDenied,
                format!("Unyank failed ({}): {}", status, msg),
            )));
        }

        Ok(())
    }

    pub fn deprecate(
        registry_url: &str,
        token: &str,
        name: &str,
        version: &str,
        deprecation: &crate::deprecation::PackageDeprecation,
    ) -> Result<(), CompilerError> {
        let (host, port) = parse_url(registry_url)?;
        let path = format!("/api/v1/packages/{}/{}/deprecate", name, version);
        let body = serde_json::to_vec(deprecation).map_err(|e| {
            CompilerError::IoError(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                format!("Failed to serialize deprecation payload: {}", e),
            ))
        })?;

        let (status, resp_bytes) =
            send_http_request("POST", &host, port, &path, Some(token), &body)?;

        if !status.starts_with("200") {
            let msg = String::from_utf8_lossy(&resp_bytes);
            return Err(CompilerError::IoError(std::io::Error::new(
                std::io::ErrorKind::PermissionDenied,
                format!("Deprecate failed ({}): {}", status, msg),
            )));
        }

        Ok(())
    }

    pub fn undeprecate(
        registry_url: &str,
        token: &str,
        name: &str,
        version: &str,
    ) -> Result<(), CompilerError> {
        let (host, port) = parse_url(registry_url)?;
        let path = format!("/api/v1/packages/{}/{}/undeprecate", name, version);

        let (status, resp_bytes) = send_http_request("POST", &host, port, &path, Some(token), &[])?;

        if !status.starts_with("200") {
            let msg = String::from_utf8_lossy(&resp_bytes);
            return Err(CompilerError::IoError(std::io::Error::new(
                std::io::ErrorKind::PermissionDenied,
                format!("Undeprecate failed ({}): {}", status, msg),
            )));
        }

        Ok(())
    }

    pub fn get_advisories(
        registry_url: &str,
        package_filter: Option<&str>,
    ) -> Result<Vec<crate::registry_server::SecurityAdvisory>, CompilerError> {
        let (host, port) = parse_url(registry_url)?;
        let path = if let Some(pkg) = package_filter {
            format!("/api/v1/advisories?package={}", pkg)
        } else {
            "/api/v1/advisories".to_string()
        };

        let (status, resp_bytes) = send_http_request("GET", &host, port, &path, None, &[])?;

        if !status.starts_with("200") {
            return Err(CompilerError::IoError(std::io::Error::new(
                std::io::ErrorKind::Other,
                format!("Failed to fetch security advisories: {}", status),
            )));
        }

        let advisories: Vec<crate::registry_server::SecurityAdvisory> =
            serde_json::from_slice(&resp_bytes).map_err(|e| {
                CompilerError::IoError(std::io::Error::new(
                    std::io::ErrorKind::InvalidData,
                    format!("Invalid advisories JSON response: {}", e),
                ))
            })?;

        Ok(advisories)
    }

    pub fn publish_advisory(
        registry_url: &str,
        token: &str,
        advisory: &crate::registry_server::SecurityAdvisory,
    ) -> Result<(), CompilerError> {
        let (host, port) = parse_url(registry_url)?;
        let body = serde_json::to_vec(advisory).unwrap();

        let (status, resp_bytes) = send_http_request(
            "POST",
            &host,
            port,
            "/api/v1/advisories",
            Some(token),
            &body,
        )?;

        if !status.starts_with("201") && !status.starts_with("200") {
            let msg = String::from_utf8_lossy(&resp_bytes);
            return Err(CompilerError::IoError(std::io::Error::new(
                std::io::ErrorKind::PermissionDenied,
                format!("Failed to publish advisory ({}): {}", status, msg),
            )));
        }

        Ok(())
    }

    pub fn get_health(registry_url: &str) -> Result<HealthInfo, CompilerError> {
        let (host, port) = parse_url(registry_url)?;
        let (status, resp_bytes) = send_http_request("GET", &host, port, "/health", None, &[])?;
        if !status.starts_with("200") {
            let msg = String::from_utf8_lossy(&resp_bytes);
            return Err(CompilerError::IoError(std::io::Error::new(
                std::io::ErrorKind::Other,
                format!("Health check failed ({}): {}", status, msg),
            )));
        }
        serde_json::from_slice(&resp_bytes).map_err(|e| {
            CompilerError::IoError(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                format!("Invalid health response: {}", e),
            ))
        })
    }

    pub fn get_stats(registry_url: &str) -> Result<StatsInfo, CompilerError> {
        let (host, port) = parse_url(registry_url)?;
        let (status, resp_bytes) = send_http_request("GET", &host, port, "/stats", None, &[])?;
        if !status.starts_with("200") {
            let msg = String::from_utf8_lossy(&resp_bytes);
            return Err(CompilerError::IoError(std::io::Error::new(
                std::io::ErrorKind::Other,
                format!("Stats check failed ({}): {}", status, msg),
            )));
        }
        serde_json::from_slice(&resp_bytes).map_err(|e| {
            CompilerError::IoError(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                format!("Invalid stats response: {}", e),
            ))
        })
    }

    pub fn whoami(registry_url: &str, token: &str) -> Result<WhoamiInfo, CompilerError> {
        let (host, port) = parse_url(registry_url)?;
        let (status, resp_bytes) =
            send_http_request("GET", &host, port, "/api/v1/auth/whoami", Some(token), &[])?;
        if !status.starts_with("200") {
            let msg = String::from_utf8_lossy(&resp_bytes);
            return Err(CompilerError::IoError(std::io::Error::new(
                std::io::ErrorKind::PermissionDenied,
                format!("Whoami failed ({}): {}", status, msg),
            )));
        }
        serde_json::from_slice(&resp_bytes).map_err(|e| {
            CompilerError::IoError(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                format!("Invalid whoami response: {}", e),
            ))
        })
    }

    pub fn revoke_key(
        registry_url: &str,
        token: &str,
        pubkey_hex: &str,
        reason: Option<&str>,
    ) -> Result<(), CompilerError> {
        let (host, port) = parse_url(registry_url)?;
        let payload = serde_json::json!({
            "pubkey_hex": pubkey_hex,
            "reason": reason
        });
        let body = serde_json::to_vec(&payload).unwrap();
        let (status, resp_bytes) = send_http_request(
            "POST",
            &host,
            port,
            "/api/v1/keys/revoke",
            Some(token),
            &body,
        )?;
        if !status.starts_with("200") {
            let msg = String::from_utf8_lossy(&resp_bytes);
            return Err(CompilerError::IoError(std::io::Error::new(
                std::io::ErrorKind::PermissionDenied,
                format!("Failed to revoke key ({}): {}", status, msg),
            )));
        }
        Ok(())
    }

    pub fn add_package_owner(
        registry_url: &str,
        token: &str,
        package: &str,
        target_username: &str,
        role: &str,
    ) -> Result<(), CompilerError> {
        let (host, port) = parse_url(registry_url)?;
        let path = format!("/api/v1/packages/{}/owners", package);
        let payload = serde_json::json!({
            "package": package,
            "username": target_username,
            "role": role
        });
        let body = serde_json::to_vec(&payload).unwrap();
        let (status, resp_bytes) =
            send_http_request("POST", &host, port, &path, Some(token), &body)?;
        if !status.starts_with("200") {
            let msg = String::from_utf8_lossy(&resp_bytes);
            return Err(CompilerError::IoError(std::io::Error::new(
                std::io::ErrorKind::PermissionDenied,
                format!("Failed to add package owner ({}): {}", status, msg),
            )));
        }
        Ok(())
    }

    pub fn remove_package_owner(
        registry_url: &str,
        token: &str,
        package: &str,
        target_username: &str,
    ) -> Result<(), CompilerError> {
        let (host, port) = parse_url(registry_url)?;
        let path = format!("/api/v1/packages/{}/owners", package);
        let payload = serde_json::json!({
            "package": package,
            "username": target_username
        });
        let body = serde_json::to_vec(&payload).unwrap();
        let (status, resp_bytes) =
            send_http_request("DELETE", &host, port, &path, Some(token), &body)?;
        if !status.starts_with("200") {
            let msg = String::from_utf8_lossy(&resp_bytes);
            return Err(CompilerError::IoError(std::io::Error::new(
                std::io::ErrorKind::PermissionDenied,
                format!("Failed to remove package owner ({}): {}", status, msg),
            )));
        }
        Ok(())
    }

    pub fn get_package_owners(
        registry_url: &str,
        package: &str,
    ) -> Result<Vec<OwnerInfo>, CompilerError> {
        let (host, port) = parse_url(registry_url)?;
        let path = format!("/api/v1/packages/{}/owners", package);
        let (status, resp_bytes) = send_http_request("GET", &host, port, &path, None, &[])?;
        if !status.starts_with("200") {
            let msg = String::from_utf8_lossy(&resp_bytes);
            return Err(CompilerError::IoError(std::io::Error::new(
                std::io::ErrorKind::Other,
                format!("Failed to get package owners ({}): {}", status, msg),
            )));
        }

        #[derive(Deserialize)]
        struct OwnersResp {
            owners: Vec<OwnerInfo>,
        }
        let resp: OwnersResp = serde_json::from_slice(&resp_bytes).map_err(|e| {
            CompilerError::IoError(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                format!("Invalid owners response: {}", e),
            ))
        })?;
        Ok(resp.owners)
    }

    pub fn create_organization(
        registry_url: &str,
        token: &str,
        name: &str,
        display_name: Option<&str>,
        description: Option<&str>,
    ) -> Result<OrgInfo, CompilerError> {
        let (host, port) = parse_url(registry_url)?;
        let payload = serde_json::json!({
            "name": name,
            "display_name": display_name,
            "description": description
        });
        let body = serde_json::to_vec(&payload).unwrap();
        let (status, resp_bytes) =
            send_http_request("POST", &host, port, "/api/v1/orgs", Some(token), &body)?;
        if !status.starts_with("201") && !status.starts_with("200") {
            let msg = String::from_utf8_lossy(&resp_bytes);
            return Err(CompilerError::IoError(std::io::Error::new(
                std::io::ErrorKind::PermissionDenied,
                format!("Failed to create organization ({}): {}", status, msg),
            )));
        }
        serde_json::from_slice(&resp_bytes).map_err(|e| {
            CompilerError::IoError(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                format!("Invalid create org response: {}", e),
            ))
        })
    }

    pub fn get_organization(registry_url: &str, name: &str) -> Result<OrgInfo, CompilerError> {
        let (host, port) = parse_url(registry_url)?;
        let path = format!("/api/v1/orgs/{}", name);
        let (status, resp_bytes) = send_http_request("GET", &host, port, &path, None, &[])?;
        if !status.starts_with("200") {
            let msg = String::from_utf8_lossy(&resp_bytes);
            return Err(CompilerError::IoError(std::io::Error::new(
                std::io::ErrorKind::Other,
                format!("Failed to get organization ({}): {}", status, msg),
            )));
        }
        serde_json::from_slice(&resp_bytes).map_err(|e| {
            CompilerError::IoError(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                format!("Invalid get org response: {}", e),
            ))
        })
    }

    pub fn add_org_member(
        registry_url: &str,
        token: &str,
        org: &str,
        username: &str,
        role: &str,
    ) -> Result<(), CompilerError> {
        let (host, port) = parse_url(registry_url)?;
        let path = format!("/api/v1/orgs/{}/members", org);
        let payload = serde_json::json!({
            "username": username,
            "role": role
        });
        let body = serde_json::to_vec(&payload).unwrap();
        let (status, resp_bytes) =
            send_http_request("POST", &host, port, &path, Some(token), &body)?;
        if !status.starts_with("200") {
            let msg = String::from_utf8_lossy(&resp_bytes);
            return Err(CompilerError::IoError(std::io::Error::new(
                std::io::ErrorKind::PermissionDenied,
                format!("Failed to add org member ({}): {}", status, msg),
            )));
        }
        Ok(())
    }

    pub fn remove_org_member(
        registry_url: &str,
        token: &str,
        org: &str,
        username: &str,
    ) -> Result<(), CompilerError> {
        let (host, port) = parse_url(registry_url)?;
        let path = format!("/api/v1/orgs/{}/members/{}", org, username);
        let (status, resp_bytes) =
            send_http_request("DELETE", &host, port, &path, Some(token), &[])?;
        if !status.starts_with("200") {
            let msg = String::from_utf8_lossy(&resp_bytes);
            return Err(CompilerError::IoError(std::io::Error::new(
                std::io::ErrorKind::PermissionDenied,
                format!("Failed to remove org member ({}): {}", status, msg),
            )));
        }
        Ok(())
    }

    pub fn get_org_packages(registry_url: &str, org: &str) -> Result<Vec<String>, CompilerError> {
        let (host, port) = parse_url(registry_url)?;
        let path = format!("/api/v1/orgs/{}/packages", org);
        let (status, resp_bytes) = send_http_request("GET", &host, port, &path, None, &[])?;
        if !status.starts_with("200") {
            let msg = String::from_utf8_lossy(&resp_bytes);
            return Err(CompilerError::IoError(std::io::Error::new(
                std::io::ErrorKind::Other,
                format!("Failed to get org packages ({}): {}", status, msg),
            )));
        }
        #[derive(Deserialize)]
        struct OrgPkgsResp {
            packages: Vec<String>,
        }
        let resp: OrgPkgsResp = serde_json::from_slice(&resp_bytes).map_err(|e| {
            CompilerError::IoError(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                format!("Invalid org packages response: {}", e),
            ))
        })?;
        Ok(resp.packages)
    }

    pub fn get_audit_logs(
        registry_url: &str,
        token: &str,
        filter_actor: Option<&str>,
        filter_action: Option<&str>,
    ) -> Result<Vec<AuditLogItem>, CompilerError> {
        let (host, port) = parse_url(registry_url)?;
        let mut path = "/api/v1/audit_logs".to_string();
        let mut queries = Vec::new();
        if let Some(act) = filter_actor {
            queries.push(format!("actor={}", act));
        }
        if let Some(act) = filter_action {
            queries.push(format!("action={}", act));
        }
        if !queries.is_empty() {
            path.push('?');
            path.push_str(&queries.join("&"));
        }
        let (status, resp_bytes) = send_http_request("GET", &host, port, &path, Some(token), &[])?;
        if !status.starts_with("200") {
            let msg = String::from_utf8_lossy(&resp_bytes);
            return Err(CompilerError::IoError(std::io::Error::new(
                std::io::ErrorKind::PermissionDenied,
                format!("Failed to get audit logs ({}): {}", status, msg),
            )));
        }
        serde_json::from_slice(&resp_bytes).map_err(|e| {
            CompilerError::IoError(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                format!("Invalid audit logs response: {}", e),
            ))
        })
    }

    pub fn verify_audit_logs(
        registry_url: &str,
        token: &str,
    ) -> Result<serde_json::Value, CompilerError> {
        let (host, port) = parse_url(registry_url)?;
        let (status, resp_bytes) = send_http_request(
            "GET",
            &host,
            port,
            "/api/v1/audit_logs/verify",
            Some(token),
            &[],
        )?;

        if !status.starts_with("200") {
            let msg = String::from_utf8_lossy(&resp_bytes);
            return Err(CompilerError::IoError(std::io::Error::new(
                std::io::ErrorKind::PermissionDenied,
                format!("Failed to verify audit logs ({}): {}", status, msg),
            )));
        }

        serde_json::from_slice(&resp_bytes).map_err(|e| {
            CompilerError::IoError(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                format!("Invalid audit log verification response: {}", e),
            ))
        })
    }

    pub fn get_federation_identity(
        registry_url: &str,
    ) -> Result<crate::federation::RegistryIdentity, CompilerError> {
        let (host, port) = parse_url(registry_url)?;
        let (status, resp_bytes) =
            send_http_request("GET", &host, port, "/api/v1/federation/identity", None, &[])?;

        if !status.starts_with("200") {
            let msg = String::from_utf8_lossy(&resp_bytes);
            return Err(CompilerError::IoError(std::io::Error::new(
                std::io::ErrorKind::NotFound,
                format!("Failed to get federation identity ({}): {}", status, msg),
            )));
        }

        serde_json::from_slice(&resp_bytes).map_err(|e| {
            CompilerError::IoError(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                format!("Invalid federation identity response: {}", e),
            ))
        })
    }

    pub fn get_federation_sync_events(
        registry_url: &str,
        since: u64,
        limit: usize,
    ) -> Result<Vec<crate::federation::ReplicationEvent>, CompilerError> {
        let (host, port) = parse_url(registry_url)?;
        let path = format!("/api/v1/federation/sync?since={}&limit={}", since, limit);
        let (status, resp_bytes) = send_http_request("GET", &host, port, &path, None, &[])?;

        if !status.starts_with("200") {
            let msg = String::from_utf8_lossy(&resp_bytes);
            return Err(CompilerError::IoError(std::io::Error::new(
                std::io::ErrorKind::NotFound,
                format!("Failed to get federation sync events ({}): {}", status, msg),
            )));
        }

        #[derive(Deserialize)]
        struct SyncResp {
            events: Vec<crate::federation::ReplicationEvent>,
        }

        let resp: SyncResp = serde_json::from_slice(&resp_bytes).map_err(|e| {
            CompilerError::IoError(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                format!("Invalid federation sync response: {}", e),
            ))
        })?;

        Ok(resp.events)
    }

    pub fn get_federation_health(
        registry_url: &str,
    ) -> Result<crate::federation::MirrorHealth, CompilerError> {
        let (host, port) = parse_url(registry_url)?;
        let (status, resp_bytes) =
            send_http_request("GET", &host, port, "/api/v1/federation/health", None, &[])?;

        if !status.starts_with("200") {
            let msg = String::from_utf8_lossy(&resp_bytes);
            return Ok(crate::federation::MirrorHealth::Unavailable {
                error: format!("HTTP status {}: {}", status, msg),
            });
        }

        #[derive(Deserialize)]
        struct HealthResp {
            status: String,
            sequence: u64,
            lag: u64,
        }

        let resp: HealthResp = match serde_json::from_slice(&resp_bytes) {
            Ok(r) => r,
            Err(e) => {
                return Ok(crate::federation::MirrorHealth::Unavailable {
                    error: format!("Failed to parse health response: {}", e),
                });
            }
        };

        if resp.status.starts_with("unavailable") {
            Ok(crate::federation::MirrorHealth::Unavailable { error: resp.status })
        } else if resp.lag > 100 || resp.status == "stale" {
            Ok(crate::federation::MirrorHealth::Stale {
                sequence: resp.sequence,
                lag: resp.lag,
            })
        } else if resp.status == "healthy" {
            Ok(crate::federation::MirrorHealth::Healthy {
                sequence: resp.sequence,
                lag: resp.lag,
            })
        } else {
            Ok(crate::federation::MirrorHealth::Degraded {
                sequence: resp.sequence,
                lag: resp.lag,
                reason: resp.status,
            })
        }
    }

    pub fn replicate_events(
        registry_url: &str,
        authoritative_pubkey: &str,
        events: &[crate::federation::ReplicationEvent],
    ) -> Result<usize, CompilerError> {
        let (host, port) = parse_url(registry_url)?;
        let payload = serde_json::json!({
            "authoritative_pubkey": authoritative_pubkey,
            "events": events
        });
        let body = serde_json::to_vec(&payload).map_err(|e| {
            CompilerError::IoError(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                format!("Failed to serialize replicate request: {}", e),
            ))
        })?;

        let (status, resp_bytes) = send_http_request(
            "POST",
            &host,
            port,
            "/api/v1/federation/replicate",
            None,
            &body,
        )?;

        if !status.starts_with("200") {
            let msg = String::from_utf8_lossy(&resp_bytes);
            return Err(CompilerError::IoError(std::io::Error::new(
                std::io::ErrorKind::Other,
                format!("Replication failed ({}): {}", status, msg),
            )));
        }

        #[derive(Deserialize)]
        struct ReplicateResp {
            applied_count: usize,
        }

        let resp: ReplicateResp = serde_json::from_slice(&resp_bytes).map_err(|e| {
            CompilerError::IoError(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                format!("Invalid replicate response JSON: {}", e),
            ))
        })?;

        Ok(resp.applied_count)
    }
}

const MAX_RESPONSE_BYTES: usize = 256 * 1024 * 1024;

fn registry_error(msg: String) -> CompilerError {
    CompilerError::IoError(std::io::Error::new(std::io::ErrorKind::InvalidInput, msg))
}

fn parse_url(url: &str) -> Result<(String, u16), CompilerError> {
    if url
        .get(..8)
        .is_some_and(|p| p.eq_ignore_ascii_case("https://"))
    {
        return Err(registry_error(format!(
            "registry URL '{}' uses https, which spm does not support yet (no TLS); use an http:// URL for a local or trusted registry",
            url
        )));
    }
    let rest = if url
        .get(..7)
        .is_some_and(|p| p.eq_ignore_ascii_case("http://"))
    {
        &url[7..]
    } else {
        url
    };
    let authority = rest.split('/').next().unwrap_or("");
    let (host, port) = match authority.split_once(':') {
        Some((h, p)) => (
            h,
            p.parse::<u16>().map_err(|_| {
                registry_error(format!(
                    "registry URL '{}' has an invalid port '{}'",
                    url, p
                ))
            })?,
        ),
        None => (authority, 80),
    };
    if host.is_empty() {
        return Err(registry_error(format!(
            "registry URL '{}' has no host",
            url
        )));
    }
    Ok((host.to_string(), port))
}

fn send_http_request(
    method: &str,
    host: &str,
    port: u16,
    path: &str,
    token_opt: Option<&str>,
    body: &[u8],
) -> Result<(String, Vec<u8>), CompilerError> {
    let addr = format!("{}:{}", host, port);
    let mut stream = TcpStream::connect(&addr).map_err(|e| {
        CompilerError::IoError(std::io::Error::new(
            std::io::ErrorKind::ConnectionRefused,
            format!("Failed to connect to registry at {}: {}", addr, e),
        ))
    })?;

    stream
        .set_read_timeout(Some(std::time::Duration::from_secs(10)))
        .ok();

    let mut req_str = format!(
        "{} {} HTTP/1.1\r\nHost: {}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n",
        method,
        path,
        // RFC 9110: the port is part of Host unless it is the scheme default (the server builds
        // archive URLs from it, so leaving it out breaks registries on other ports).
        if port == 80 { host.to_string() } else { addr.clone() },
        body.len()
    );

    if let Some(token) = token_opt {
        req_str.push_str(&format!("Authorization: Bearer {}\r\n", token));
    }
    req_str.push_str("\r\n");

    stream
        .write_all(req_str.as_bytes())
        .map_err(CompilerError::IoError)?;
    if !body.is_empty() {
        stream.write_all(body).map_err(CompilerError::IoError)?;
    }
    stream.flush().map_err(CompilerError::IoError)?;

    let too_big = || registry_error("registry response larger than 256 MiB".to_string());
    let mut buffer = Vec::new();
    let mut temp = [0u8; 4096];
    let mut header_end = None;
    // None = the response carried no Content-Length: the body runs to EOF (connection close).
    let mut content_length: Option<usize> = None;
    // The body is complete only at EOF when there is no Content-Length, or once Content-Length
    // bytes past the headers have arrived. A read error or timeout before that, or EOF short of
    // Content-Length, is a truncated response and never a short body.
    let mut read_failed = false;

    loop {
        match stream.read(&mut temp) {
            Ok(0) => break,
            Ok(n) => {
                buffer.extend_from_slice(&temp[..n]);
                if header_end.is_none() {
                    if let Some(pos) = find_subsequence(&buffer, b"\r\n\r\n") {
                        header_end = Some(pos + 4);
                        let header_text = String::from_utf8_lossy(&buffer[..pos]);
                        for line in header_text.lines() {
                            if line.to_lowercase().starts_with("content-length:") {
                                let cl = line[15..].trim().parse::<usize>().map_err(|_| {
                                    registry_error(format!(
                                        "registry response has a malformed Content-Length: '{}'",
                                        line[15..].trim()
                                    ))
                                })?;
                                if cl > MAX_RESPONSE_BYTES {
                                    return Err(too_big());
                                }
                                content_length = Some(cl);
                            }
                        }
                    }
                }
                if let Some(h_end) = header_end {
                    if buffer.len() - h_end > MAX_RESPONSE_BYTES {
                        return Err(too_big());
                    }
                    if let Some(cl) = content_length {
                        if buffer.len() >= h_end + cl {
                            break;
                        }
                    }
                } else if buffer.len() > MAX_RESPONSE_BYTES {
                    return Err(too_big());
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(_) => {
                read_failed = true;
                break;
            }
        }
    }

    if buffer.is_empty() {
        return Err(CompilerError::IoError(std::io::Error::new(
            std::io::ErrorKind::UnexpectedEof,
            "Empty response from registry server",
        )));
    }
    let truncated = |msg: String| {
        CompilerError::IoError(std::io::Error::new(std::io::ErrorKind::UnexpectedEof, msg))
    };
    match (header_end, content_length) {
        (Some(h_end), Some(cl)) if buffer.len() < h_end + cl => {
            return Err(truncated(format!(
                "registry response truncated: {} of {} bytes",
                buffer.len() - h_end,
                cl
            )));
        }
        _ if read_failed => {
            return Err(truncated(
                "registry response truncated before end of stream".to_string(),
            ));
        }
        _ => {}
    }

    let h_end = header_end.unwrap_or(buffer.len());
    let header_text = String::from_utf8_lossy(&buffer[..h_end]);
    let status_line = header_text.lines().next().unwrap_or("HTTP/1.1 500 Error");
    // "HTTP/1.1 400 Bad Request" -> "400 Bad Request": keep the whole reason phrase, which may
    // hold spaces. A status line with no reason phrase gives "400 " as before.
    let status_line = status_line.trim();
    let status_code = match status_line.split_once(' ') {
        Some((_, rest)) if !rest.trim().is_empty() => {
            let rest = rest.trim();
            if rest.contains(' ') {
                rest.to_string()
            } else {
                format!("{} ", rest)
            }
        }
        _ => "500 Internal Error".to_string(),
    };

    let body_bytes = if h_end < buffer.len() {
        buffer[h_end..].to_vec()
    } else {
        Vec::new()
    };

    Ok((status_code, body_bytes))
}

fn find_subsequence(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack
        .windows(needle.len())
        .position(|window| window == needle)
}
