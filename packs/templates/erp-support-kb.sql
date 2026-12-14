-- @title: ERP — Support Tickets & Knowledge Base
-- @category: ERP Support
-- @description: Customer support helpdesk tickets with priority/status workflows plus categorized Knowledge Base articles (from public_supabase_schema).

CREATE TABLE support_tickets (
    id TEXT PRIMARY KEY,
    business_id TEXT NOT NULL,
    contact_id TEXT,
    deal_id TEXT,
    subject TEXT NOT NULL,
    description TEXT,
    status TEXT NOT NULL DEFAULT 'open' CHECK (status IN ('open', 'in_progress', 'resolved', 'closed')),
    priority TEXT NOT NULL DEFAULT 'medium' CHECK (priority IN ('low', 'medium', 'high')),
    assigned_to TEXT,
    created_by TEXT NOT NULL
);

CREATE TABLE crm_kb_categories (
    id TEXT PRIMARY KEY,
    business_id TEXT NOT NULL,
    name TEXT NOT NULL,
    description TEXT
);

CREATE TABLE crm_kb_articles (
    id TEXT PRIMARY KEY,
    business_id TEXT NOT NULL,
    category_id TEXT REFERENCES crm_kb_categories(id),
    title TEXT NOT NULL,
    content TEXT NOT NULL,
    author_id TEXT,
    status TEXT NOT NULL DEFAULT 'draft' CHECK (status IN ('draft', 'published', 'internal'))
);
