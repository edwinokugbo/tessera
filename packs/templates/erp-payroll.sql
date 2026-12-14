-- @title: ERP — Payroll Runs, Salary Structures & Appraisals
-- @category: ERP HRM
-- @description: Earnings/deduction types, employee salary structures, payroll runs & payslip lines, leave balances, and performance appraisals (from public_supabase_schema).

CREATE TABLE earning_types (
    id TEXT PRIMARY KEY,
    business_id TEXT,
    name TEXT NOT NULL,
    code TEXT NOT NULL,
    category TEXT NOT NULL DEFAULT 'fixed',
    default_value REAL NOT NULL DEFAULT 0,
    is_taxable BOOLEAN NOT NULL DEFAULT true,
    is_active BOOLEAN NOT NULL DEFAULT true
);

CREATE TABLE deduction_types (
    id TEXT PRIMARY KEY,
    business_id TEXT NOT NULL,
    name TEXT NOT NULL,
    code TEXT NOT NULL,
    value_type TEXT NOT NULL DEFAULT 'percentage' CHECK (value_type IN ('percentage', 'fixed')),
    default_value REAL NOT NULL DEFAULT 0,
    is_statutory BOOLEAN NOT NULL DEFAULT false,
    statutory_type TEXT,
    calculation_rule JSON
);

CREATE TABLE employee_salary_structures (
    id TEXT PRIMARY KEY,
    employee_id TEXT NOT NULL,
    business_id TEXT,
    earning_type_id TEXT REFERENCES earning_types(id),
    amount REAL NOT NULL CHECK (amount >= 0),
    effective_date TEXT NOT NULL
);

CREATE TABLE employee_deductions (
    id TEXT PRIMARY KEY,
    employee_id TEXT NOT NULL,
    deduction_type_id TEXT NOT NULL REFERENCES deduction_types(id),
    value REAL NOT NULL DEFAULT 0
);

CREATE TABLE payroll_runs (
    id TEXT PRIMARY KEY,
    business_id TEXT NOT NULL,
    period_start TEXT NOT NULL,
    period_end TEXT NOT NULL,
    pay_date TEXT NOT NULL,
    status TEXT NOT NULL DEFAULT 'draft' CHECK (status IN ('draft', 'approved', 'paid', 'cancelled')),
    total_gross REAL NOT NULL DEFAULT 0,
    total_deductions REAL NOT NULL DEFAULT 0,
    total_net REAL NOT NULL DEFAULT 0,
    currency TEXT NOT NULL DEFAULT 'NGN',
    transaction_id TEXT,
    created_by TEXT NOT NULL
);

CREATE TABLE payroll_run_lines (
    id TEXT PRIMARY KEY,
    payroll_run_id TEXT NOT NULL REFERENCES payroll_runs(id),
    employee_id TEXT NOT NULL,
    gross REAL NOT NULL DEFAULT 0,
    tax_deduction REAL NOT NULL DEFAULT 0,
    pension_deduction REAL NOT NULL DEFAULT 0,
    other_deductions JSON NOT NULL DEFAULT '{}',
    net REAL NOT NULL DEFAULT 0,
    currency TEXT NOT NULL DEFAULT 'NGN'
);

CREATE TABLE leave_types (
    id TEXT PRIMARY KEY,
    business_id TEXT NOT NULL,
    name TEXT NOT NULL,
    days_per_year REAL NOT NULL DEFAULT 0 CHECK (days_per_year >= 0)
);

CREATE TABLE leave_balances (
    id TEXT PRIMARY KEY,
    employee_id TEXT NOT NULL,
    leave_type_id TEXT NOT NULL REFERENCES leave_types(id),
    year INTEGER NOT NULL,
    balance_days REAL NOT NULL DEFAULT 0
);

CREATE TABLE hrm_appraisals (
    id TEXT PRIMARY KEY,
    business_id TEXT NOT NULL,
    employee_id TEXT NOT NULL,
    period_start TEXT NOT NULL,
    period_end TEXT NOT NULL,
    rating INTEGER CHECK (rating >= 1 AND rating <= 5),
    manager_comments TEXT,
    employee_comments TEXT,
    status TEXT NOT NULL DEFAULT 'draft' CHECK (status IN ('draft', 'completed'))
);
