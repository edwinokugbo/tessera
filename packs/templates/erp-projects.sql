-- @title: ERP — Project Management, Milestones, Tasks & Time Logs
-- @category: ERP Project Management
-- @description: Client and internal projects, milestone tracking, Kanban/sprint tasks with priority/status, and billable time logs.

CREATE TABLE projects (
    id TEXT PRIMARY KEY,
    business_id TEXT NOT NULL,
    project_code TEXT NOT NULL UNIQUE,
    name TEXT NOT NULL,
    client_id TEXT,
    manager_id TEXT NOT NULL,
    start_date TEXT NOT NULL,
    due_date TEXT,
    budget REAL NOT NULL DEFAULT 0 CHECK (budget >= 0),
    currency TEXT NOT NULL DEFAULT 'USD',
    status TEXT NOT NULL DEFAULT 'planning' CHECK (status IN ('planning', 'active', 'on_hold', 'completed', 'cancelled')),
    description TEXT
);

CREATE TABLE project_milestones (
    id TEXT PRIMARY KEY,
    project_id TEXT NOT NULL REFERENCES projects(id),
    title TEXT NOT NULL,
    due_date TEXT NOT NULL,
    status TEXT NOT NULL DEFAULT 'pending' CHECK (status IN ('pending', 'in_progress', 'completed', 'missed')),
    sort_order INTEGER NOT NULL DEFAULT 0
);

CREATE TABLE project_tasks (
    id TEXT PRIMARY KEY,
    project_id TEXT NOT NULL REFERENCES projects(id),
    milestone_id TEXT REFERENCES project_milestones(id),
    title TEXT NOT NULL,
    description TEXT,
    assignee_id TEXT,
    priority TEXT NOT NULL DEFAULT 'medium' CHECK (priority IN ('low', 'medium', 'high', 'urgent')),
    status TEXT NOT NULL DEFAULT 'todo' CHECK (status IN ('todo', 'in_progress', 'review', 'done', 'blocked')),
    estimated_hours REAL DEFAULT 0 CHECK (estimated_hours >= 0),
    due_date TEXT
);

CREATE TABLE project_time_logs (
    id TEXT PRIMARY KEY,
    project_id TEXT NOT NULL REFERENCES projects(id),
    task_id TEXT REFERENCES project_tasks(id),
    user_id TEXT NOT NULL,
    work_date TEXT NOT NULL,
    hours REAL NOT NULL CHECK (hours > 0 AND hours <= 24),
    billable BOOLEAN NOT NULL DEFAULT true,
    notes TEXT
);
