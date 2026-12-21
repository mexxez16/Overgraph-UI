//! Semantic zoom for node labels (audit N16, round 31).
//!
//! At low zoom there is no room for text, and the full identity (`key`) is unreadable.
//! Hence three tiers: no labels → one type name per type (`label`) →
//! identity (`key`). At the type tier each type is named only once (the caller remembers
//! the types already labeled) — otherwise the same type name would appear 100 times on screen.
//! Pure logic, so that the tiers are tested on the host instead of only "feeling" right in the browser.

/// Below this zoom level nothing is labeled (points only).
pub const TYPE_ZOOM: f64 = 0.25;
/// From this zoom level on, the identity (`key`) is labeled instead of the type name.
pub const IDENTITY_ZOOM: f64 = 1.15;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tier {
    None,
    Type,
    Identity,
}

pub fn tier(zoom: f64) -> Tier {
    if !zoom.is_finite() || zoom < TYPE_ZOOM {
        Tier::None
    } else if zoom < IDENTITY_ZOOM {
        Tier::Type
    } else {
        Tier::Identity
    }
}

/// Text for a node label at this zoom level. Falls back to the respective other field
/// when one of them is empty (`key` can be the type name for aggregated meta nodes).
pub fn label_for<'a>(zoom: f64, label: &'a str, key: &'a str) -> Option<&'a str> {
    let prefer = |a: &'a str, b: &'a str| -> Option<&'a str> {
        if !a.is_empty() {
            Some(a)
        } else if !b.is_empty() {
            Some(b)
        } else {
            None
        }
    };
    match tier(zoom) {
        Tier::None => None,
        Tier::Type => prefer(label, key),
        Tier::Identity => prefer(key, label),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tiers_follow_zoom() {
        assert_eq!(tier(0.2), Tier::None);
        assert_eq!(tier(0.24), Tier::None);
        // the boundary belongs to the type tier
        assert_eq!(tier(TYPE_ZOOM), Tier::Type);
        assert_eq!(tier(0.3), Tier::Type);
        assert_eq!(tier(1.0), Tier::Type);
        assert_eq!(tier(IDENTITY_ZOOM), Tier::Identity);
        assert_eq!(tier(8.0), Tier::Identity);
        assert_eq!(tier(f64::NAN), Tier::None);
    }

    #[test]
    fn low_zoom_shows_type_high_zoom_shows_identity() {
        assert_eq!(label_for(0.2, "quiz", "quiz:abstract.group"), None);
        assert_eq!(label_for(0.8, "quiz", "quiz:abstract.group"), Some("quiz"));
        assert_eq!(label_for(2.0, "quiz", "quiz:abstract.group"), Some("quiz:abstract.group"));
    }

    #[test]
    fn empty_fields_fall_back() {
        assert_eq!(label_for(2.0, "quiz", ""), Some("quiz"));
        assert_eq!(label_for(0.8, "", "id-7"), Some("id-7"));
        assert_eq!(label_for(2.0, "", ""), None);
    }
}
