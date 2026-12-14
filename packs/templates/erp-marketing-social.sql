-- @title: ERP — Marketing Campaigns & Social Inbox
-- @category: ERP Marketing
-- @description: Audience segments, email/SMS broadcast campaigns & delivery logs, connected social accounts, scheduled posts, and AI-scored social inbox (from public_supabase_schema).

CREATE TABLE contact_segments (
    id TEXT PRIMARY KEY,
    business_id TEXT NOT NULL,
    name TEXT NOT NULL,
    filter_config JSON NOT NULL DEFAULT '{}'
);

CREATE TABLE broadcast_campaigns (
    id TEXT PRIMARY KEY,
    business_id TEXT NOT NULL,
    name TEXT NOT NULL,
    segment_id TEXT REFERENCES contact_segments(id),
    channel TEXT NOT NULL CHECK (channel IN ('email', 'sms')),
    subject TEXT,
    body TEXT NOT NULL,
    status TEXT NOT NULL DEFAULT 'draft' CHECK (status IN ('draft', 'sending', 'sent', 'cancelled')),
    sent_at TEXT,
    created_by TEXT,
    metadata JSON DEFAULT '{}'
);

CREATE TABLE broadcast_log (
    id TEXT PRIMARY KEY,
    campaign_id TEXT NOT NULL REFERENCES broadcast_campaigns(id),
    contact_id TEXT NOT NULL,
    channel TEXT NOT NULL CHECK (channel IN ('email', 'sms')),
    status TEXT NOT NULL DEFAULT 'pending' CHECK (status IN ('pending', 'sent', 'failed', 'delivered')),
    error_message TEXT,
    sent_at TEXT
);

CREATE TABLE social_accounts (
    id TEXT PRIMARY KEY,
    business_id TEXT NOT NULL,
    platform TEXT NOT NULL CHECK (platform IN ('facebook', 'x', 'instagram', 'linkedin', 'tiktok', 'gmail')),
    account_id TEXT NOT NULL,
    account_name TEXT,
    credential_type TEXT NOT NULL DEFAULT 'oauth' CHECK (credential_type IN ('oauth', 'api_key')),
    is_active BOOLEAN NOT NULL DEFAULT true
);

CREATE TABLE social_posts (
    id TEXT PRIMARY KEY,
    business_id TEXT NOT NULL,
    account_id TEXT NOT NULL REFERENCES social_accounts(id),
    platform TEXT NOT NULL CHECK (platform IN ('facebook', 'x', 'instagram', 'linkedin', 'tiktok')),
    content TEXT NOT NULL,
    media_urls JSON DEFAULT '[]',
    scheduled_at TEXT,
    published_at TEXT,
    status TEXT NOT NULL DEFAULT 'draft' CHECK (status IN ('draft', 'pending_approval', 'approved', 'scheduled', 'published', 'failed')),
    approved_by TEXT,
    created_by TEXT NOT NULL
);

CREATE TABLE social_inbox_items (
    id TEXT PRIMARY KEY,
    business_id TEXT NOT NULL,
    account_id TEXT NOT NULL REFERENCES social_accounts(id),
    platform TEXT NOT NULL CHECK (platform IN ('facebook', 'x', 'instagram', 'linkedin', 'tiktok')),
    item_type TEXT NOT NULL CHECK (item_type IN ('dm', 'mention', 'comment')),
    external_id TEXT NOT NULL,
    author_handle TEXT,
    author_name TEXT,
    body TEXT NOT NULL,
    contact_id TEXT,
    deal_id TEXT,
    assigned_to TEXT,
    status TEXT NOT NULL DEFAULT 'new' CHECK (status IN ('new', 'in_progress', 'done', 'archived')),
    sentiment TEXT CHECK (sentiment IN ('positive', 'neutral', 'negative')),
    product_priority_score INTEGER DEFAULT 0,
    ai_intent TEXT CHECK (ai_intent IN ('inquiry', 'lead', 'support', 'complaint', 'spam', 'other'))
);
