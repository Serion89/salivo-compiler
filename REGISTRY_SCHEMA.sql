-- =============================================================================
-- SALIVO PACKAGE REGISTRY DATABASE SCHEMA (REGISTRY_SCHEMA.sql)
-- Target RDBMS: PostgreSQL 16+
-- Production DDL for registry.salivo.org
-- =============================================================================

CREATE EXTENSION IF NOT EXISTS "uuid-ossp";
CREATE EXTENSION IF NOT EXISTS "pgcrypto";

-- -----------------------------------------------------------------------------
-- 1. USERS & AUTHENTICATION
-- -----------------------------------------------------------------------------

CREATE TABLE users (
    id UUID PRIMARY KEY DEFAULT uuid_generate_v4(),
    username VARCHAR(64) UNIQUE NOT NULL,
    email VARCHAR(255) UNIQUE NOT NULL,
    password_hash VARCHAR(255) NOT NULL,
    display_name VARCHAR(128),
    avatar_url TEXT,
    bio TEXT,
    is_verified BOOLEAN DEFAULT FALSE NOT NULL,
    is_admin BOOLEAN DEFAULT FALSE NOT NULL,
    mfa_secret VARCHAR(128),
    mfa_enabled BOOLEAN DEFAULT FALSE NOT NULL,
    ed25519_public_key TEXT,
    created_at TIMESTAMPTZ DEFAULT CURRENT_TIMESTAMP NOT NULL,
    updated_at TIMESTAMPTZ DEFAULT CURRENT_TIMESTAMP NOT NULL
);

CREATE INDEX idx_users_username ON users(username);
CREATE INDEX idx_users_email ON users(email);

-- -----------------------------------------------------------------------------
-- 2. PERSONAL ACCESS TOKENS (PATs)
-- -----------------------------------------------------------------------------

CREATE TABLE personal_access_tokens (
    id UUID PRIMARY KEY DEFAULT uuid_generate_v4(),
    user_id UUID NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    name VARCHAR(128) NOT NULL,
    token_hash VARCHAR(255) UNIQUE NOT NULL,
    token_prefix VARCHAR(16) NOT NULL,
    scopes TEXT[] NOT NULL DEFAULT '{"publish", "yank", "read"}',
    expires_at TIMESTAMPTZ,
    last_used_at TIMESTAMPTZ,
    created_at TIMESTAMPTZ DEFAULT CURRENT_TIMESTAMP NOT NULL
);

CREATE INDEX idx_pats_user_id ON personal_access_tokens(user_id);
CREATE INDEX idx_pats_token_hash ON personal_access_tokens(token_hash);

-- -----------------------------------------------------------------------------
-- 3. ORGANIZATIONS & TEAM ACCESS
-- -----------------------------------------------------------------------------

CREATE TABLE organizations (
    id UUID PRIMARY KEY DEFAULT uuid_generate_v4(),
    name VARCHAR(64) UNIQUE NOT NULL,
    display_name VARCHAR(128),
    description TEXT,
    website_url TEXT,
    avatar_url TEXT,
    created_at TIMESTAMPTZ DEFAULT CURRENT_TIMESTAMP NOT NULL,
    updated_at TIMESTAMPTZ DEFAULT CURRENT_TIMESTAMP NOT NULL
);

CREATE INDEX idx_organizations_name ON organizations(name);

CREATE TABLE org_members (
    id UUID PRIMARY KEY DEFAULT uuid_generate_v4(),
    org_id UUID NOT NULL REFERENCES organizations(id) ON DELETE CASCADE,
    user_id UUID NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    role VARCHAR(32) NOT NULL CHECK (role IN ('owner', 'admin', 'member')),
    created_at TIMESTAMPTZ DEFAULT CURRENT_TIMESTAMP NOT NULL,
    UNIQUE(org_id, user_id)
);

CREATE INDEX idx_org_members_org_id ON org_members(org_id);
CREATE INDEX idx_org_members_user_id ON org_members(user_id);

-- -----------------------------------------------------------------------------
-- 4. PACKAGES & OWNERSHIP
-- -----------------------------------------------------------------------------

CREATE TABLE packages (
    id UUID PRIMARY KEY DEFAULT uuid_generate_v4(),
    name VARCHAR(128) UNIQUE NOT NULL,
    description TEXT,
    homepage_url TEXT,
    repository_url TEXT,
    documentation_url TEXT,
    license VARCHAR(64),
    keywords TEXT[],
    categories TEXT[],
    owner_user_id UUID REFERENCES users(id) ON DELETE SET NULL,
    owner_org_id UUID REFERENCES organizations(id) ON DELETE SET NULL,
    total_downloads BIGINT DEFAULT 0 NOT NULL,
    is_yanked BOOLEAN DEFAULT FALSE NOT NULL,
    created_at TIMESTAMPTZ DEFAULT CURRENT_TIMESTAMP NOT NULL,
    updated_at TIMESTAMPTZ DEFAULT CURRENT_TIMESTAMP NOT NULL
);

CREATE INDEX idx_packages_name ON packages(name);
CREATE INDEX idx_packages_keywords ON packages USING GIN(keywords);
CREATE INDEX idx_packages_categories ON packages USING GIN(categories);
CREATE INDEX idx_packages_downloads ON packages(total_downloads DESC);

CREATE TABLE package_owners (
    id UUID PRIMARY KEY DEFAULT uuid_generate_v4(),
    package_id UUID NOT NULL REFERENCES packages(id) ON DELETE CASCADE,
    user_id UUID REFERENCES users(id) ON DELETE CASCADE,
    org_id UUID REFERENCES organizations(id) ON DELETE CASCADE,
    role VARCHAR(32) NOT NULL DEFAULT 'owner' CHECK (role IN ('owner', 'maintainer')),
    created_at TIMESTAMPTZ DEFAULT CURRENT_TIMESTAMP NOT NULL
);

CREATE INDEX idx_package_owners_package_id ON package_owners(package_id);

-- -----------------------------------------------------------------------------
-- 5. PACKAGE VERSIONS & ARTIFACTS
-- -----------------------------------------------------------------------------

CREATE TABLE package_versions (
    id UUID PRIMARY KEY DEFAULT uuid_generate_v4(),
    package_id UUID NOT NULL REFERENCES packages(id) ON DELETE CASCADE,
    version VARCHAR(32) NOT NULL,
    salivo_version_req VARCHAR(64) NOT NULL DEFAULT '>=1.0.0',
    edition VARCHAR(32) NOT NULL DEFAULT '2026',
    readme_md TEXT,
    archive_size_bytes BIGINT NOT NULL,
    checksum_sha256 VARCHAR(64) NOT NULL,
    signature_ed25519 TEXT NOT NULL,
    publisher_user_id UUID NOT NULL REFERENCES users(id),
    downloads BIGINT DEFAULT 0 NOT NULL,
    is_yanked BOOLEAN DEFAULT FALSE NOT NULL,
    yank_reason TEXT,
    created_at TIMESTAMPTZ DEFAULT CURRENT_TIMESTAMP NOT NULL,
    UNIQUE(package_id, version)
);

CREATE INDEX idx_package_versions_pkg_v ON package_versions(package_id, version);
CREATE INDEX idx_package_versions_checksum ON package_versions(checksum_sha256);

-- -----------------------------------------------------------------------------
-- 6. DEPENDENCIES & FEATURES
-- -----------------------------------------------------------------------------

CREATE TABLE dependencies (
    id UUID PRIMARY KEY DEFAULT uuid_generate_v4(),
    version_id UUID NOT NULL REFERENCES package_versions(id) ON DELETE CASCADE,
    dep_package_name VARCHAR(128) NOT NULL,
    version_req VARCHAR(64) NOT NULL,
    kind VARCHAR(32) NOT NULL DEFAULT 'normal' CHECK (kind IN ('normal', 'dev', 'build')),
    is_optional BOOLEAN DEFAULT FALSE NOT NULL,
    target_platform VARCHAR(64),
    features TEXT[],
    created_at TIMESTAMPTZ DEFAULT CURRENT_TIMESTAMP NOT NULL
);

CREATE INDEX idx_dependencies_version_id ON dependencies(version_id);
CREATE INDEX idx_dependencies_dep_name ON dependencies(dep_package_name);

CREATE TABLE package_features (
    id UUID PRIMARY KEY DEFAULT uuid_generate_v4(),
    version_id UUID NOT NULL REFERENCES package_versions(id) ON DELETE CASCADE,
    feature_name VARCHAR(64) NOT NULL,
    dependencies TEXT[] NOT NULL DEFAULT '{}',
    created_at TIMESTAMPTZ DEFAULT CURRENT_TIMESTAMP NOT NULL,
    UNIQUE(version_id, feature_name)
);

CREATE INDEX idx_package_features_version_id ON package_features(version_id);

-- -----------------------------------------------------------------------------
-- 7. AUDIT LOGGING & SECURITY
-- -----------------------------------------------------------------------------

CREATE TABLE audit_logs (
    id UUID PRIMARY KEY DEFAULT uuid_generate_v4(),
    actor_id UUID REFERENCES users(id),
    action VARCHAR(64) NOT NULL,
    target_type VARCHAR(64) NOT NULL,
    target_id UUID NOT NULL,
    ip_address INET,
    user_agent TEXT,
    metadata JSONB,
    created_at TIMESTAMPTZ DEFAULT CURRENT_TIMESTAMP NOT NULL
);

CREATE INDEX idx_audit_logs_actor ON audit_logs(actor_id);
CREATE INDEX idx_audit_logs_action ON audit_logs(action);
CREATE INDEX idx_audit_logs_created_at ON audit_logs(created_at DESC);
