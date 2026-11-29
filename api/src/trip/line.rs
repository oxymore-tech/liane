use std::collections::HashMap;

use chrono::{DateTime, Duration, Utc};
use sqlx::FromRow;
use uuid::Uuid;

use crate::trip::model::{StopTime, TripDirection, TripStop};

#[derive(Debug, Clone, FromRow)]
pub struct StopOnLine {
    pub rallying_point_id: Uuid,
    pub label: String,
    pub city: String,
    pub ordinal: i32,
    pub distance_meters: i32,
}

impl StopOnLine {
    pub fn to_trip_stop(&self) -> TripStop {
        TripStop {
            id: self.rallying_point_id,
            label: self.label.clone(),
            city: self.city.clone(),
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct Line {
    pub duration_seconds: Option<i32>,
    pub stops: Vec<StopOnLine>,
}

#[derive(Debug, Clone, Copy)]
pub struct Section<'a> {
    pub direction: TripDirection,
    pub from: &'a Uuid,
    pub to: &'a Uuid,
}

pub fn find<'a>(stops: &'a [StopOnLine], stop_id: &Uuid) -> Option<&'a StopOnLine> {
    stops.iter().find(|stop| &stop.rallying_point_id == stop_id)
}

/// Rang d'un arrêt dans le sens du trajet : il croît du départ vers l'arrivée.
pub fn rank(stops: &[StopOnLine], direction: TripDirection, stop_id: &Uuid) -> Option<i32> {
    let stop = find(stops, stop_id)?;
    Some(match direction {
        TripDirection::Outbound => stop.ordinal,
        TripDirection::Return => -stop.ordinal,
    })
}

pub fn is_within(stops: &[StopOnLine], trip: Section, from: &Uuid, to: &Uuid) -> bool {
    let rank_of = |stop_id| rank(stops, trip.direction, stop_id);
    match (
        rank_of(trip.from),
        rank_of(from),
        rank_of(to),
        rank_of(trip.to),
    ) {
        (Some(trip_from), Some(from), Some(to), Some(trip_to)) => {
            trip_from <= from && from < to && to <= trip_to
        }
        _ => false,
    }
}

/// La partie du tronçon habituel du membre que couvre le trajet, s'il y en a une.
pub fn clamped_section(
    stops: &[StopOnLine],
    trip: Section,
    member_from: &Uuid,
    member_to: &Uuid,
) -> Option<(Uuid, Uuid)> {
    let rank_of = |stop_id| rank(stops, trip.direction, stop_id);
    let from = if rank_of(member_from)? < rank_of(trip.from)? {
        *trip.from
    } else {
        *member_from
    };
    let to = if rank_of(member_to)? > rank_of(trip.to)? {
        *trip.to
    } else {
        *member_to
    };
    (rank_of(&from)? < rank_of(&to)?).then_some((from, to))
}

/// La liane ne connaît que sa durée totale : l'heure de passage à un arrêt est estimée au prorata
/// de la distance parcourue, arrondie à la minute.
pub fn stop_times(line: &Line, trip: Section, departure_time: DateTime<Utc>) -> Vec<StopTime> {
    let stops = &line.stops;
    let total_meters = stops
        .iter()
        .map(|stop| stop.distance_meters)
        .max()
        .unwrap_or(0);
    let (Some(duration_seconds), Some(origin), Some(from_rank), Some(to_rank)) = (
        line.duration_seconds.filter(|_| total_meters > 0),
        find(stops, trip.from),
        rank(stops, trip.direction, trip.from),
        rank(stops, trip.direction, trip.to),
    ) else {
        return Vec::new();
    };

    let mut covered: Vec<(i32, &StopOnLine)> = stops
        .iter()
        .filter_map(|stop| {
            let stop_rank = rank(stops, trip.direction, &stop.rallying_point_id)?;
            (from_rank..=to_rank)
                .contains(&stop_rank)
                .then_some((stop_rank, stop))
        })
        .collect();
    covered.sort_by_key(|(stop_rank, _)| *stop_rank);

    covered
        .into_iter()
        .map(|(_, stop)| {
            let meters = i64::from((stop.distance_meters - origin.distance_meters).abs());
            let seconds = i64::from(duration_seconds) * meters / i64::from(total_meters);
            StopTime {
                stop_id: stop.rallying_point_id,
                time: departure_time + Duration::minutes((seconds + 30) / 60),
            }
        })
        .collect()
}

pub fn by_liane(rows: Vec<(Uuid, Option<i32>, StopOnLine)>) -> HashMap<Uuid, Line> {
    let mut lines: HashMap<Uuid, Line> = HashMap::new();
    for (liane_id, duration_seconds, stop) in rows {
        let line = lines.entry(liane_id).or_default();
        line.duration_seconds = duration_seconds;
        line.stops.push(stop);
    }
    lines
}

#[cfg(test)]
pub mod tests {
    use chrono::TimeZone;

    use super::*;

    pub fn line() -> (Vec<StopOnLine>, Vec<Uuid>) {
        let ids: Vec<Uuid> = (0..4).map(|_| Uuid::now_v7()).collect();
        let stops = ids
            .iter()
            .enumerate()
            .map(|(index, id)| StopOnLine {
                rallying_point_id: *id,
                label: format!("Arrêt {index}"),
                city: String::new(),
                ordinal: index as i32,
                distance_meters: index as i32 * 10_000,
            })
            .collect();
        (stops, ids)
    }

    fn departure() -> DateTime<Utc> {
        Utc.with_ymd_and_hms(2026, 11, 30, 6, 30, 0).unwrap()
    }

    fn minutes_after_departure(times: &[StopTime]) -> Vec<i64> {
        times
            .iter()
            .map(|stop_time| (stop_time.time - departure()).num_minutes())
            .collect()
    }

    #[test]
    fn passing_times_follow_the_distance_from_the_trip_start() {
        let (stops, ids) = line();
        let line = Line {
            duration_seconds: Some(45 * 60),
            stops,
        };
        let outbound = Section {
            direction: TripDirection::Outbound,
            from: &ids[1],
            to: &ids[3],
        };
        let times = stop_times(&line, outbound, departure());
        assert_eq!(
            times
                .iter()
                .map(|stop_time| stop_time.stop_id)
                .collect::<Vec<_>>(),
            vec![ids[1], ids[2], ids[3]]
        );
        assert_eq!(minutes_after_departure(&times), vec![0, 15, 30]);

        let back = Section {
            direction: TripDirection::Return,
            from: &ids[3],
            to: &ids[0],
        };
        let times = stop_times(&line, back, departure());
        assert_eq!(
            times.first().map(|stop_time| stop_time.stop_id),
            Some(ids[3])
        );
        assert_eq!(minutes_after_departure(&times), vec![0, 15, 30, 45]);
    }

    #[test]
    fn passing_times_are_rounded_to_the_minute() {
        let (stops, ids) = line();
        let line = Line {
            duration_seconds: Some(40 * 60 + 40),
            stops,
        };
        let section = Section {
            direction: TripDirection::Outbound,
            from: &ids[0],
            to: &ids[3],
        };
        assert_eq!(
            minutes_after_departure(&stop_times(&line, section, departure())),
            vec![0, 14, 27, 41]
        );
    }

    #[test]
    fn without_a_known_duration_no_passing_time_is_given() {
        let (stops, ids) = line();
        let section = Section {
            direction: TripDirection::Outbound,
            from: &ids[0],
            to: &ids[3],
        };
        let unknown = Line {
            duration_seconds: None,
            stops: stops.clone(),
        };
        assert!(stop_times(&unknown, section, departure()).is_empty());

        let flat = Line {
            duration_seconds: Some(600),
            stops: stops
                .into_iter()
                .map(|stop| StopOnLine {
                    distance_meters: 0,
                    ..stop
                })
                .collect(),
        };
        assert!(stop_times(&flat, section, departure()).is_empty());
    }

    #[test]
    fn the_usual_section_of_a_member_is_clamped_to_the_trip() {
        let (stops, ids) = line();
        let outbound = Section {
            direction: TripDirection::Outbound,
            from: &ids[1],
            to: &ids[2],
        };
        assert_eq!(
            clamped_section(&stops, outbound, &ids[0], &ids[3]),
            Some((ids[1], ids[2]))
        );
        assert_eq!(clamped_section(&stops, outbound, &ids[2], &ids[3]), None);

        let back = Section {
            direction: TripDirection::Return,
            from: &ids[3],
            to: &ids[0],
        };
        assert_eq!(
            clamped_section(&stops, back, &ids[2], &ids[1]),
            Some((ids[2], ids[1]))
        );
    }
}
