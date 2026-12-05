// SPDX-License-Identifier: AGPL-3.0-or-later
//! The part of a house that linked devices share: the layout (floors, walls, furniture, doors and windows) and the Wi-Fi
//! measurements. Where a device sits, its door training, its sound scans and what it learned about people and pets stay on
//! that device, because they depend on its own hardware and position.

use crate::model::*;
use crate::new_id;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SharedOpening {
    pub kind: OpeningKind,
    pub x: f32,
    pub y: f32,
    pub horizontal: bool,
    pub label: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SharedFloor {
    pub name: String,
    pub level: i32,
    pub walls: Vec<UserWall>,
    pub objects: Vec<PlacedObject>,
    pub openings: Vec<SharedOpening>,
    pub spots: Vec<Spot>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SharedPlan {
    /// Name of the device that sends it.
    pub origin: String,
    /// When the layout was last edited (ms). The newest plan wins.
    pub rev: u64,
    pub floors: Vec<SharedFloor>,
}

impl SharedPlan {
    /// A plan with no walls, furniture or doors is never sent or taken: an empty new device must not wipe a real plan.
    pub fn is_empty(&self) -> bool {
        self.floors.iter().all(|f| f.walls.is_empty() && f.objects.is_empty() && f.openings.is_empty())
    }
}

pub fn has_layout(floors: &[Floor]) -> bool {
    floors.iter().any(|f| !f.walls.is_empty() || !f.objects.is_empty() || !f.openings.is_empty())
}

/// What this device shares. Its own measurements go out under its name; measurements it got from others stay with them.
pub fn export(floors: &[Floor], origin: &str, rev: u64) -> SharedPlan {
    SharedPlan {
        origin: origin.to_string(),
        rev,
        floors: floors
            .iter()
            .map(|f| SharedFloor {
                name: f.name.clone(),
                level: f.level,
                walls: f.walls.clone(),
                objects: f.objects.clone(),
                openings: f.openings.iter().map(|o| SharedOpening { kind: o.kind, x: o.x, y: o.y, horizontal: o.horizontal, label: o.label.clone() }).collect(),
                spots: f.spots.iter().filter(|s| s.source.is_none()).map(|s| Spot { source: Some(origin.to_string()), ..s.clone() }).collect(),
            })
            .collect(),
    }
}

#[derive(Debug, Default, PartialEq)]
pub struct MergeReport {
    pub floors_added: usize,
    pub spots_taken: usize,
    pub openings_kept_training: usize,
}

/// Take a shared plan into this device's floors. Floors are matched by level. The layout is replaced by the incoming one. This
/// device keeps its own spots, computer position, door training and sound scans. Spots from the sender replace the older
/// spots from the same sender.
pub fn merge(floors: &mut Vec<Floor>, plan: &SharedPlan) -> MergeReport {
    let mut rep = MergeReport::default();
    for sf in &plan.floors {
        let idx = match floors.iter().position(|f| f.level == sf.level) {
            Some(i) => i,
            None => {
                floors.push(Floor { id: new_id(), name: sf.name.clone(), level: sf.level, spots: vec![], openings: vec![], room_scans: vec![], objects: vec![], walls: vec![], computer: None });
                rep.floors_added += 1;
                floors.len() - 1
            }
        };
        let f = &mut floors[idx];
        f.name = sf.name.clone();
        f.walls = sf.walls.clone();
        f.objects = sf.objects.clone();
        let old = std::mem::take(&mut f.openings);
        for so in &sf.openings {
            let keep = old.iter().find(|o| o.kind == so.kind && (o.x - so.x).hypot(o.y - so.y) < 0.4);
            let mut o = Opening { id: keep.map_or_else(new_id, |k| k.id.clone()), kind: so.kind, x: so.x, y: so.y, horizontal: so.horizontal, label: so.label.clone(), training: vec![] };
            if let Some(k) = keep {
                o.training = k.training.clone();
                if !o.training.is_empty() {
                    rep.openings_kept_training += 1;
                }
            }
            f.openings.push(o);
        }
        f.spots.retain(|s| s.source.as_deref() != Some(plan.origin.as_str()));
        for s in &sf.spots {
            f.spots.push(Spot { source: Some(plan.origin.clone()), ..s.clone() });
            rep.spots_taken += 1;
        }
    }
    rep
}

#[cfg(test)]
mod tests {
    use super::*;

    fn floor(level: i32) -> Floor {
        Floor { id: new_id(), name: format!("L{level}"), level, spots: vec![], openings: vec![], room_scans: vec![], objects: vec![], walls: vec![], computer: None }
    }
    fn spot(x: f32) -> Spot {
        Spot { id: new_id(), x, y: 1.0, label: None, taken_unix: 1, aps: vec![], source: None }
    }

    /// LOGIC CHECK (hand-made plans): a new device takes the layout and the sender's spots, keeps its own spots, computer
    /// position and door training, and an empty plan is recognised so it can never wipe a real one.
    #[test]
    fn logic_check_sync_merge() {
        // device A has a layout and spots
        let mut a = vec![floor(0), floor(1)];
        a[0].walls.push(UserWall { id: "w".into(), a: (0.0, 0.0), b: (5.0, 0.0) });
        a[0].openings.push(Opening { id: "o".into(), kind: OpeningKind::Door, x: 2.0, y: 0.0, horizontal: true, label: Some("Front door".into()), training: vec![] });
        a[0].spots.push(spot(1.0));
        let plan = export(&a, "Living room", 100);
        assert!(!plan.is_empty());
        assert_eq!(plan.floors[0].spots[0].source.as_deref(), Some("Living room"));
        // device B is new and blank, except for its own computer position
        let mut b = vec![floor(0)];
        b[0].computer = Some((3.0, 3.0));
        b[0].spots.push(spot(9.0));
        let rep = merge(&mut b, &plan);
        assert_eq!(rep.floors_added, 1);
        assert_eq!(b.len(), 2);
        assert_eq!(b[0].walls.len(), 1);
        assert_eq!(b[0].openings[0].label.as_deref(), Some("Front door"));
        assert_eq!(b[0].computer, Some((3.0, 3.0)), "computer position stays local");
        assert!(b[0].spots.iter().any(|s| s.x == 9.0 && s.source.is_none()), "own spot kept");
        assert_eq!(b[0].spots.iter().filter(|s| s.source.as_deref() == Some("Living room")).count(), 1);
        // a second sync replaces the sender's spots instead of piling up
        let _ = merge(&mut b, &plan);
        assert_eq!(b[0].spots.iter().filter(|s| s.source.is_some()).count(), 1);
        // door training stays on the device that recorded it
        b[0].openings[0].training.push(TrainingSegment { state: OpenState::Closed, taken_unix: 1, aps: vec![] });
        let rep = merge(&mut b, &plan);
        assert_eq!(rep.openings_kept_training, 1);
        assert_eq!(b[0].openings[0].training.len(), 1);
        // an empty plan is recognised
        assert!(export(&[floor(0)], "X", 5).is_empty());
        assert!(!has_layout(&[floor(0)]));
        assert!(has_layout(&a));
        // measurements taken by other devices are not passed on again
        assert!(export(&b, "Bedroom", 7).floors[0].spots.iter().all(|s| s.source.as_deref() == Some("Bedroom") && s.x == 9.0));
    }
}
