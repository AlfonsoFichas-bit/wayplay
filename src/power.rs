use std::fs;
use std::path::Path;

const POWER_SUPPLY_DIR: &str = "/sys/class/power_supply";

/// Returns `true` when the system is running on discharging battery power
/// without an active AC/Mains supply.
///
/// Desktops without batteries and laptops connected to AC power return `false`.
pub fn is_on_battery() -> bool {
    is_on_battery_in_dir(Path::new(POWER_SUPPLY_DIR))
}

fn is_on_battery_in_dir(dir: &Path) -> bool {
    let Ok(entries) = fs::read_dir(dir) else {
        return false;
    };

    let mut supplies = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_dir() {
            continue;
        }
        let Ok(kind) = fs::read_to_string(path.join("type")) else {
            continue;
        };
        let online = fs::read_to_string(path.join("online")).ok();
        let status = fs::read_to_string(path.join("status")).ok();
        supplies.push((kind, online, status));
    }

    let refs: Vec<(&str, Option<&str>, Option<&str>)> = supplies
        .iter()
        .map(|(k, o, s)| (k.as_str(), o.as_deref(), s.as_deref()))
        .collect();
    evaluate_power_supplies(&refs)
}

/// Pure evaluation over `(type, online, status)` readings from `/sys/class/power_supply/*`.
fn evaluate_power_supplies(supplies: &[(&str, Option<&str>, Option<&str>)]) -> bool {
    let mut discharging_battery = false;

    for &(kind, online, status) in supplies {
        let kind = kind.trim();
        if kind.eq_ignore_ascii_case("Mains") && online.is_some_and(|v| v.trim() == "1") {
            return false;
        }
        if kind.eq_ignore_ascii_case("Battery")
            && status.is_some_and(|v| v.trim().eq_ignore_ascii_case("Discharging"))
        {
            discharging_battery = true;
        }
    }

    discharging_battery
}

#[cfg(test)]
mod tests {
    use super::evaluate_power_supplies;

    #[test]
    fn desktop_without_supplies_is_not_on_battery() {
        assert!(!evaluate_power_supplies(&[]));
    }

    #[test]
    fn laptop_plugged_in_is_not_on_battery() {
        let supplies = [
            ("Mains\n", Some("1\n"), None),
            ("Battery\n", None, Some("Charging\n")),
        ];
        assert!(!evaluate_power_supplies(&supplies));
    }

    #[test]
    fn mains_online_overrides_discharging_secondary_battery() {
        let supplies = [
            ("Mains\n", Some("1\n"), None),
            ("Battery\n", None, Some("Discharging\n")),
        ];
        assert!(!evaluate_power_supplies(&supplies));
    }

    #[test]
    fn laptop_unplugged_and_discharging_is_on_battery() {
        let supplies = [
            ("Mains\n", Some("0\n"), None),
            ("Battery\n", None, Some("Discharging\n")),
        ];
        assert!(evaluate_power_supplies(&supplies));
    }

    #[test]
    fn full_battery_without_mains_file_is_not_discharging() {
        let supplies = [("Battery\n", None, Some("Full\n"))];
        assert!(!evaluate_power_supplies(&supplies));
    }
}
