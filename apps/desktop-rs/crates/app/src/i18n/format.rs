pub struct Format {
    pub unit_mb: &'static str,
    pub unit_gb: &'static str,
    pub unit_second: &'static str,
    pub unit_minute: &'static str,
    pub unit_hour: &'static str,
    pub unit_day: &'static str,
    pub since_now: &'static str,
    pub since_minutes: &'static str,
    pub since_hours: &'static str,
    pub since_days: &'static str,
}

pub(super) const EN: Format = Format {
    unit_mb: "MB",
    unit_gb: "GB",
    unit_second: "s",
    unit_minute: "min",
    unit_hour: "h",
    unit_day: "d",
    since_now: "just now",
    since_minutes: "{count} min ago",
    since_hours: "{count} h ago",
    since_days: "{count} d ago",
};

pub(super) const FR: Format = Format {
    unit_mb: "Mo",
    unit_gb: "Go",
    unit_second: "s",
    unit_minute: "min",
    unit_hour: "h",
    unit_day: "j",
    since_now: "à l'instant",
    since_minutes: "il y a {count} min",
    since_hours: "il y a {count} h",
    since_days: "il y a {count} j",
};
