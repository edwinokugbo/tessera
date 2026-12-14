-- @title: ERP — General Ledger, Chart of Accounts & Expenses
-- @category: ERP Finance
-- @description: Core double-entry accounting: chart of accounts, journal entries, and expense tracking (distilled from Sirius2 acct_*).

CREATE TABLE chart_of_accounts (
    id TEXT PRIMARY KEY,
    account_number INTEGER NOT NULL UNIQUE,
    account_name TEXT NOT NULL,
    account_type TEXT NOT NULL CHECK (account_type IN ('asset', 'liability', 'equity', 'income', 'expense')),
    financial_statement TEXT NOT NULL DEFAULT 'balance_sheet' CHECK (financial_statement IN ('balance_sheet', 'income_statement')),
    balance REAL NOT NULL DEFAULT 0,
    status TEXT NOT NULL DEFAULT 'active' CHECK (status IN ('active', 'inactive'))
);

CREATE TABLE journal_entries (
    id TEXT PRIMARY KEY,
    entry_date TEXT NOT NULL,
    account_id TEXT NOT NULL REFERENCES chart_of_accounts(id),
    description TEXT NOT NULL,
    reference TEXT,
    debit REAL NOT NULL DEFAULT 0 CHECK (debit >= 0),
    credit REAL NOT NULL DEFAULT 0 CHECK (credit >= 0),
    created_by TEXT NOT NULL
);

CREATE TABLE expenses (
    id TEXT PRIMARY KEY,
    expense_date TEXT NOT NULL,
    category TEXT NOT NULL,
    account_id TEXT REFERENCES chart_of_accounts(id),
    description TEXT NOT NULL,
    amount REAL NOT NULL CHECK (amount > 0),
    payment_method TEXT NOT NULL DEFAULT 'cash' CHECK (payment_method IN ('cash', 'bank_transfer', 'check', 'card')),
    recorded_by TEXT NOT NULL,
    status TEXT NOT NULL DEFAULT 'paid' CHECK (status IN ('paid', 'pending', 'overdue'))
);
