-- @title: ERP — Tax Configurations, Returns & Compliance
-- @category: ERP Finance
-- @description: VAT/tax rates, tax configurations, tax returns & line items, tax calculations, and employee tax declarations (from public_supabase_schema).

CREATE TABLE tax_configurations (
    id TEXT PRIMARY KEY,
    business_id TEXT NOT NULL UNIQUE,
    country TEXT NOT NULL,
    tin TEXT,
    firs_registration_date TEXT,
    company_size TEXT,
    vat_registration_number TEXT,
    fiscal_year_start TEXT NOT NULL,
    fiscal_year_end TEXT NOT NULL,
    auto_calculate_vat BOOLEAN NOT NULL DEFAULT true,
    default_vat_rate REAL NOT NULL DEFAULT 7.5 CHECK (default_vat_rate >= 0),
    created_at TEXT NOT NULL
);

CREATE TABLE taxes (
    id TEXT PRIMARY KEY,
    business_id TEXT NOT NULL,
    name TEXT NOT NULL,
    rate REAL NOT NULL DEFAULT 0 CHECK (rate >= 0),
    add_to_receipts BOOLEAN NOT NULL DEFAULT false,
    add_to_invoices BOOLEAN NOT NULL DEFAULT false,
    is_active BOOLEAN NOT NULL DEFAULT true
);

CREATE TABLE tax_returns (
    id TEXT PRIMARY KEY,
    business_id TEXT NOT NULL,
    return_type TEXT NOT NULL,
    period_start TEXT NOT NULL,
    period_end TEXT NOT NULL,
    status TEXT NOT NULL DEFAULT 'draft' CHECK (status IN ('draft', 'submitted', 'approved', 'filed', 'rejected')),
    din TEXT,
    filing_date TEXT,
    submission_reference TEXT,
    total_amount REAL NOT NULL DEFAULT 0,
    currency TEXT NOT NULL DEFAULT 'NGN',
    created_by TEXT NOT NULL,
    notes TEXT
);

CREATE TABLE tax_return_lines (
    id TEXT PRIMARY KEY,
    tax_return_id TEXT NOT NULL REFERENCES tax_returns(id),
    line_type TEXT NOT NULL,
    description TEXT NOT NULL,
    amount REAL NOT NULL DEFAULT 0,
    vat_amount REAL DEFAULT 0,
    source_document_id TEXT,
    source_transaction_id TEXT,
    sort_order INTEGER NOT NULL DEFAULT 0
);

CREATE TABLE tax_calculations (
    id TEXT PRIMARY KEY,
    business_id TEXT NOT NULL,
    calculation_type TEXT NOT NULL,
    period_start TEXT NOT NULL,
    period_end TEXT NOT NULL,
    calculated_data JSON NOT NULL,
    total_tax_due REAL NOT NULL DEFAULT 0,
    status TEXT NOT NULL DEFAULT 'calculated' CHECK (status IN ('calculated', 'filed', 'paid'))
);

CREATE TABLE tax_declarations (
    id TEXT PRIMARY KEY,
    employee_id TEXT,
    business_id TEXT,
    fiscal_year TEXT NOT NULL,
    declaration_type TEXT NOT NULL,
    amount REAL NOT NULL DEFAULT 0 CHECK (amount >= 0),
    proof_url TEXT,
    status TEXT NOT NULL DEFAULT 'pending' CHECK (status IN ('pending', 'approved', 'rejected')),
    remarks TEXT
);
