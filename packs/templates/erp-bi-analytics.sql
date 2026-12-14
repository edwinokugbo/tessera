-- @title: ERP — Business Intelligence & Analytics Projects
-- @category: ERP Analytics
-- @description: BI workspaces, internal/external data sources, AI/analytics model configs, and generated insights (from public_supabase_schema).

CREATE TABLE bi_projects (
    id TEXT PRIMARY KEY,
    business_id TEXT NOT NULL,
    name TEXT NOT NULL,
    description TEXT,
    context TEXT,
    default_model_id TEXT
);

CREATE TABLE bi_sources (
    id TEXT PRIMARY KEY,
    project_id TEXT NOT NULL REFERENCES bi_projects(id),
    business_id TEXT NOT NULL,
    source_type TEXT NOT NULL CHECK (source_type IN ('internal', 'external')),
    name TEXT NOT NULL,
    config JSON DEFAULT '{}',
    is_active BOOLEAN NOT NULL DEFAULT true
);

CREATE TABLE bi_models (
    id TEXT PRIMARY KEY,
    project_id TEXT REFERENCES bi_projects(id),
    business_id TEXT,
    name TEXT NOT NULL,
    provider TEXT NOT NULL,
    model_name TEXT NOT NULL,
    api_key_secret_name TEXT,
    is_default BOOLEAN NOT NULL DEFAULT false,
    config JSON DEFAULT '{}'
);

CREATE TABLE bi_insights (
    id TEXT PRIMARY KEY,
    project_id TEXT NOT NULL REFERENCES bi_projects(id),
    business_id TEXT NOT NULL,
    title TEXT NOT NULL,
    summary TEXT,
    payload JSON DEFAULT '{}',
    created_at TEXT NOT NULL
);
