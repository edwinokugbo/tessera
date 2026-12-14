-- @title: ERP — Multi-Currency Accounts, Transactions & Commercial Documents
-- @category: ERP Finance
-- @description: Hierarchical accounts, multi-currency financial transactions, commercial documents (invoices/quotes/bills/POs), and document line items (from public_supabase_schema).

CREATE TABLE accounts (
    id TEXT PRIMARY KEY,
    business_id TEXT NOT NULL,
    code TEXT NOT NULL,
    name TEXT NOT NULL,
    account_type TEXT NOT NULL CHECK (account_type IN ('asset', 'liability', 'equity', 'income', 'expense')),
    parent_id TEXT REFERENCES accounts(id),
    is_system BOOLEAN NOT NULL DEFAULT false
);

CREATE TABLE transactions (
    id TEXT PRIMARY KEY,
    business_id TEXT NOT NULL,
    tx_type TEXT NOT NULL CHECK (tx_type IN ('income', 'expense', 'transfer', 'journal', 'adjustment')),
    tx_date TEXT NOT NULL,
    reference TEXT,
    description TEXT,
    total_amount REAL NOT NULL DEFAULT 0,
    currency TEXT NOT NULL DEFAULT 'NGN',
    document_currency TEXT,
    exchange_rate REAL DEFAULT 1,
    payment_method TEXT,
    vat_amount REAL NOT NULL DEFAULT 0,
    is_taxable BOOLEAN NOT NULL DEFAULT true,
    source TEXT NOT NULL DEFAULT 'manual',
    contact_id TEXT,
    document_id TEXT,
    receipt_url TEXT,
    created_by TEXT NOT NULL
);

CREATE TABLE documents (
    id TEXT PRIMARY KEY,
    business_id TEXT NOT NULL,
    doc_type TEXT NOT NULL CHECK (doc_type IN ('invoice', 'quote', 'bill', 'purchase_order', 'credit_note', 'receipt')),
    status TEXT NOT NULL DEFAULT 'draft' CHECK (status IN ('draft', 'sent', 'approved', 'partially_paid', 'paid', 'overdue', 'void')),
    document_number TEXT NOT NULL,
    contact_id TEXT,
    transaction_id TEXT REFERENCES transactions(id),
    issue_date TEXT NOT NULL,
    due_date TEXT,
    currency TEXT NOT NULL DEFAULT 'NGN',
    subtotal REAL NOT NULL DEFAULT 0,
    tax_total REAL NOT NULL DEFAULT 0,
    discount_total REAL NOT NULL DEFAULT 0,
    total REAL NOT NULL DEFAULT 0,
    vat_amount REAL NOT NULL DEFAULT 0,
    exchange_rate REAL DEFAULT 1,
    base_currency_total REAL,
    notes TEXT,
    terms TEXT,
    created_by TEXT NOT NULL
);

CREATE TABLE document_lines (
    id TEXT PRIMARY KEY,
    document_id TEXT NOT NULL REFERENCES documents(id),
    product_id TEXT,
    description TEXT NOT NULL,
    quantity REAL NOT NULL DEFAULT 1 CHECK (quantity > 0),
    unit TEXT NOT NULL DEFAULT 'pcs',
    unit_price REAL NOT NULL DEFAULT 0,
    discount_pct REAL NOT NULL DEFAULT 0 CHECK (discount_pct >= 0 AND discount_pct <= 100),
    tax_rate REAL NOT NULL DEFAULT 0 CHECK (tax_rate >= 0),
    vat_amount REAL NOT NULL DEFAULT 0,
    amount REAL NOT NULL DEFAULT 0,
    quantity_received REAL NOT NULL DEFAULT 0,
    sort_order INTEGER NOT NULL DEFAULT 0
);
