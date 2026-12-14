-- @title: ERP — Cash Receipts & Payments
-- @category: ERP Finance
-- @description: Record cash received, customer/vendor payments, payment methods, and references (distilled from Sirius2 acct_payments & cashier_till).

CREATE TABLE cash_receipts (
    id TEXT PRIMARY KEY,
    receipt_number TEXT UNIQUE,
    invoice_id TEXT,
    customer_name TEXT NOT NULL,
    payment_date TEXT NOT NULL,
    amount REAL NOT NULL CHECK (amount > 0),
    payment_method TEXT NOT NULL DEFAULT 'cash' CHECK (payment_method IN ('cash', 'bank_transfer', 'check', 'card', 'mobile_money')),
    direction TEXT NOT NULL DEFAULT 'in' CHECK (direction IN ('in', 'out')),
    reference TEXT,
    received_by TEXT NOT NULL,
    status TEXT NOT NULL DEFAULT 'paid' CHECK (status IN ('paid', 'pending', 'overdue')),
    notes TEXT
);
