-- @title: ERP — Sales Pipeline, Deals, Sequences & Bookings
-- @category: ERP CRM & Sales
-- @description: Deal stages, weighted revenue pipeline, automated sales sequences, enrollments, meeting bookings, and verified prospects (from public_supabase_schema).

CREATE TABLE deal_stages (
    id TEXT PRIMARY KEY,
    business_id TEXT NOT NULL,
    name TEXT NOT NULL,
    sort_order INTEGER NOT NULL DEFAULT 0,
    probability_pct INTEGER CHECK (probability_pct >= 0 AND probability_pct <= 100)
);

CREATE TABLE deals (
    id TEXT PRIMARY KEY,
    business_id TEXT NOT NULL,
    contact_id TEXT,
    stage_id TEXT NOT NULL REFERENCES deal_stages(id),
    name TEXT NOT NULL,
    value REAL NOT NULL DEFAULT 0 CHECK (value >= 0),
    currency TEXT NOT NULL DEFAULT 'NGN',
    expected_close_date TEXT,
    owner_id TEXT,
    source TEXT,
    lead_score REAL DEFAULT 0,
    probability_pct INTEGER CHECK (probability_pct >= 0 AND probability_pct <= 100),
    weighted_value REAL DEFAULT 0,
    forecast_category TEXT NOT NULL DEFAULT 'pipeline' CHECK (forecast_category IN ('pipeline', 'best_case', 'commit', 'omitted')),
    next_step TEXT,
    notes TEXT
);

CREATE TABLE sales_sequences (
    id TEXT PRIMARY KEY,
    business_id TEXT NOT NULL,
    name TEXT NOT NULL,
    description TEXT,
    is_active BOOLEAN NOT NULL DEFAULT true
);

CREATE TABLE sales_sequence_steps (
    id TEXT PRIMARY KEY,
    sequence_id TEXT NOT NULL REFERENCES sales_sequences(id),
    step_number INTEGER NOT NULL CHECK (step_number >= 1),
    channel TEXT NOT NULL CHECK (channel IN ('email', 'sms', 'call', 'linkedin', 'task')),
    template_id TEXT,
    wait_days INTEGER DEFAULT 0,
    wait_hours INTEGER DEFAULT 0,
    is_automatic BOOLEAN NOT NULL DEFAULT true
);

CREATE TABLE sales_enrollments (
    id TEXT PRIMARY KEY,
    business_id TEXT NOT NULL,
    sequence_id TEXT NOT NULL REFERENCES sales_sequences(id),
    contact_id TEXT NOT NULL,
    status TEXT NOT NULL DEFAULT 'active' CHECK (status IN ('active', 'paused', 'completed', 'bounced', 'unsubscribed')),
    current_step_number INTEGER NOT NULL DEFAULT 1,
    next_step_at TEXT
);

CREATE TABLE sales_bookings (
    id TEXT PRIMARY KEY,
    business_id TEXT NOT NULL,
    agent_id TEXT NOT NULL,
    contact_id TEXT,
    prospect_name TEXT NOT NULL,
    prospect_email TEXT NOT NULL,
    start_at TEXT NOT NULL,
    end_at TEXT NOT NULL,
    status TEXT NOT NULL DEFAULT 'confirmed' CHECK (status IN ('confirmed', 'rescheduled', 'cancelled', 'completed')),
    notes TEXT
);

CREATE TABLE verified_prospects (
    id TEXT PRIMARY KEY,
    business_id TEXT NOT NULL,
    full_name TEXT,
    email TEXT NOT NULL,
    phone TEXT,
    job_title TEXT,
    company_name TEXT,
    domain TEXT NOT NULL,
    source_url TEXT,
    is_verified BOOLEAN NOT NULL DEFAULT false,
    verification_status TEXT NOT NULL DEFAULT 'unknown',
    social_links JSON DEFAULT '{}',
    additional_data JSON DEFAULT '{}'
);
