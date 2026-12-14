-- @title: ERP — Budgets, Bank Reconciliation & Recurring Billing
-- @category: ERP Finance
-- @description: Monthly account budgets, imported bank statement reconciliation, recurring invoices, and credit note applications (from public_supabase_schema).

CREATE TABLE budgets (
    id TEXT PRIMARY KEY,
    business_id TEXT NOT NULL,
    account_id TEXT NOT NULL,
    year INTEGER NOT NULL CHECK (year >= 2000 AND year <= 2100),
    month INTEGER NOT NULL CHECK (month >= 1 AND month <= 12),
    amount REAL NOT NULL DEFAULT 0
);

CREATE TABLE bank_statement_lines (
    id TEXT PRIMARY KEY,
    business_id TEXT NOT NULL,
    account_id TEXT NOT NULL,
    line_date TEXT NOT NULL,
    description TEXT,
    amount REAL NOT NULL,
    balance REAL,
    reconciled_transaction_id TEXT
);

CREATE TABLE recurring_invoices (
    id TEXT PRIMARY KEY,
    business_id TEXT NOT NULL,
    contact_id TEXT,
    name TEXT,
    billing_interval TEXT NOT NULL DEFAULT 'monthly' CHECK (billing_interval IN ('weekly', 'biweekly', 'monthly', 'quarterly', 'yearly')),
    start_date TEXT NOT NULL,
    end_date TEXT,
    next_run_date TEXT NOT NULL,
    status TEXT NOT NULL DEFAULT 'active' CHECK (status IN ('active', 'paused', 'completed', 'cancelled')),
    currency TEXT NOT NULL DEFAULT 'NGN',
    notes TEXT,
    terms TEXT,
    created_by TEXT NOT NULL
);

CREATE TABLE recurring_invoice_lines (
    id TEXT PRIMARY KEY,
    recurring_invoice_id TEXT NOT NULL REFERENCES recurring_invoices(id),
    product_id TEXT,
    description TEXT NOT NULL,
    quantity REAL NOT NULL DEFAULT 1 CHECK (quantity > 0),
    unit TEXT NOT NULL DEFAULT 'pcs',
    unit_price REAL NOT NULL DEFAULT 0 CHECK (unit_price >= 0),
    discount_pct REAL NOT NULL DEFAULT 0 CHECK (discount_pct >= 0 AND discount_pct <= 100),
    tax_rate REAL NOT NULL DEFAULT 0 CHECK (tax_rate >= 0),
    amount REAL NOT NULL DEFAULT 0,
    sort_order INTEGER NOT NULL DEFAULT 0
);

CREATE TABLE credit_note_applications (
    id TEXT PRIMARY KEY,
    business_id TEXT NOT NULL,
    credit_note_id TEXT NOT NULL,
    invoice_id TEXT,
    amount_applied REAL NOT NULL CHECK (amount_applied > 0),
    created_by TEXT
);
