-- @title: HMS — Patients, Appointments, Vitals & Admissions
-- @category: HMS Clinical
-- @description: Hospital/clinic patient registration, outpatient appointments, vital signs, and ward admissions (distilled from Sirius2 HMS).

CREATE TABLE patients (
    id TEXT PRIMARY KEY,
    hospital_no TEXT UNIQUE,
    full_name TEXT NOT NULL,
    date_of_birth TEXT NOT NULL,
    sex TEXT NOT NULL DEFAULT 'Female' CHECK (sex IN ('Male', 'Female', 'Other')),
    phone TEXT,
    blood_type TEXT,
    genotype TEXT,
    allergies TEXT,
    sponsor TEXT NOT NULL DEFAULT 'Self Sponsored',
    card_type TEXT NOT NULL DEFAULT 'personal' CHECK (card_type IN ('personal', 'family', 'corporate', 'hmo')),
    status TEXT NOT NULL DEFAULT 'active' CHECK (status IN ('active', 'inactive', 'pending'))
);

CREATE TABLE appointments (
    id TEXT PRIMARY KEY,
    patient_id TEXT NOT NULL REFERENCES patients(id),
    appointment_type TEXT NOT NULL DEFAULT 'consultation',
    doctor_name TEXT,
    appointment_date TEXT NOT NULL,
    symptoms TEXT,
    fee REAL NOT NULL DEFAULT 0 CHECK (fee >= 0),
    payment_status TEXT NOT NULL DEFAULT 'pending' CHECK (payment_status IN ('pending', 'paid', 'overdue')),
    status TEXT NOT NULL DEFAULT 'pending' CHECK (status IN ('pending', 'active', 'inactive')),
    notes TEXT
);

CREATE TABLE vital_signs (
    id TEXT PRIMARY KEY,
    patient_id TEXT NOT NULL REFERENCES patients(id),
    reading_date TEXT NOT NULL,
    temperature TEXT,
    blood_pressure TEXT,
    pulse TEXT,
    respiration TEXT,
    oxygen_sat TEXT,
    weight_kg REAL CHECK (weight_kg > 0),
    blood_sugar TEXT,
    recorded_by TEXT NOT NULL,
    notes TEXT
);

CREATE TABLE admissions (
    id TEXT PRIMARY KEY,
    patient_id TEXT NOT NULL REFERENCES patients(id),
    ward TEXT NOT NULL,
    bed TEXT,
    room_type TEXT NOT NULL DEFAULT 'ward',
    admitted_at TEXT NOT NULL,
    discharged_at TEXT,
    daily_rate REAL NOT NULL DEFAULT 0 CHECK (daily_rate >= 0),
    status TEXT NOT NULL DEFAULT 'active' CHECK (status IN ('active', 'pending', 'inactive')),
    notes TEXT
);
