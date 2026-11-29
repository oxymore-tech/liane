use std::collections::HashMap;

use chrono::{DateTime, Duration, Utc};
use sqlx::FromRow;
use uuid::Uuid;

use crate::fr_time::paris_day_from_monday;
use crate::liane::model::Direction;
use crate::liane_request::model::WeekDays;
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

pub fn stop_times_through(
    line: &Line,
    direction: TripDirection,
    anchor: &Uuid,
    anchor_time: DateTime<Utc>,
) -> Vec<StopTime> {
    let by_ordinal = |stop: &&StopOnLine| stop.ordinal;
    let (Some(first), Some(last)) = (
        line.stops.iter().min_by_key(by_ordinal),
        line.stops.iter().max_by_key(by_ordinal),
    ) else {
        return Vec::new();
    };
    let (from, to) = match direction {
        TripDirection::Outbound => (first, last),
        TripDirection::Return => (last, first),
    };
    let whole = Section {
        direction,
        from: &from.rallying_point_id,
        to: &to.rallying_point_id,
    };
    let times = stop_times(line, whole, anchor_time);
    let Some(shift) = times
        .iter()
        .find(|stop_time| &stop_time.stop_id == anchor)
        .map(|at_anchor| anchor_time - at_anchor.time)
    else {
        return Vec::new();
    };
    times
        .into_iter()
        .map(|stop_time| StopTime {
            time: stop_time.time + shift,
            ..stop_time
        })
        .collect()
}

#[derive(Debug, Clone, FromRow)]
pub struct Habit {
    pub liane_id: Uuid,
    pub board_rp_id: Uuid,
    pub alight_rp_id: Uuid,
    pub week_days: WeekDays,
    pub direction: Direction,
}

impl Habit {
    fn section(&self, direction: TripDirection) -> Option<(&Uuid, &Uuid)> {
        match (direction, self.direction) {
            (TripDirection::Outbound, Direction::Outbound | Direction::Both) => {
                Some((&self.board_rp_id, &self.alight_rp_id))
            }
            (TripDirection::Return, Direction::Return | Direction::Both) => {
                Some((&self.alight_rp_id, &self.board_rp_id))
            }
            _ => None,
        }
    }
}

pub struct Offer<'a> {
    pub section: Section<'a>,
    pub departure_time: DateTime<Utc>,
    pub seats_left: i32,
}

pub fn concerns(
    stops: &[StopOnLine],
    section: Section,
    departure_time: DateTime<Utc>,
    habit: &Habit,
) -> bool {
    let Some((from, to)) = habit.section(section.direction) else {
        return false;
    };
    habit.week_days.has(paris_day_from_monday(departure_time))
        && is_within(stops, section, from, to)
}

pub fn suits(stops: &[StopOnLine], offer: &Offer, habit: &Habit) -> bool {
    offer.seats_left > 0 && concerns(stops, offer.section, offer.departure_time, habit)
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
    fn passing_times_through_a_stop_start_before_it_and_keep_its_time() {
        let (stops, ids) = line();
        let line = Line {
            duration_seconds: Some(45 * 60),
            stops,
        };
        let outbound = stop_times_through(&line, TripDirection::Outbound, &ids[1], departure());
        assert_eq!(minutes_after_departure(&outbound), vec![-15, 0, 15, 30]);

        let back = stop_times_through(&line, TripDirection::Return, &ids[1], departure());
        assert_eq!(
            back.first().map(|stop_time| stop_time.stop_id),
            Some(ids[3])
        );
        assert_eq!(minutes_after_departure(&back), vec![-30, -15, 0, 15]);

        let unknown = Line {
            duration_seconds: None,
            ..line
        };
        assert!(
            stop_times_through(&unknown, TripDirection::Outbound, &ids[1], departure()).is_empty()
        );
    }

    fn habit(ids: &[Uuid], week_days: &str, direction: Direction) -> Habit {
        Habit {
            liane_id: Uuid::now_v7(),
            board_rp_id: ids[1],
            alight_rp_id: ids[2],
            week_days: WeekDays::try_from(week_days.to_string()).unwrap(),
            direction,
        }
    }

    fn monday_offer<'a>(direction: TripDirection, from: &'a Uuid, to: &'a Uuid) -> Offer<'a> {
        Offer {
            section: Section {
                direction,
                from,
                to,
            },
            departure_time: departure(),
            seats_left: 1,
        }
    }

    #[test]
    fn a_trip_on_one_of_my_days_covering_my_section_with_a_seat_left_suits_me() {
        let (stops, ids) = line();
        let offer = monday_offer(TripDirection::Outbound, &ids[0], &ids[3]);
        assert!(suits(
            &stops,
            &offer,
            &habit(&ids, "1000000", Direction::Both)
        ));
    }

    #[test]
    fn a_trip_on_a_day_i_did_not_tick_does_not_suit_me() {
        let (stops, ids) = line();
        let offer = monday_offer(TripDirection::Outbound, &ids[0], &ids[3]);
        assert!(!suits(
            &stops,
            &offer,
            &habit(&ids, "0111111", Direction::Both)
        ));
    }

    #[test]
    fn a_trip_that_does_not_cover_my_whole_section_does_not_suit_me() {
        let (stops, ids) = line();
        let stops_short = monday_offer(TripDirection::Outbound, &ids[0], &ids[1]);
        let starts_late = monday_offer(TripDirection::Outbound, &ids[2], &ids[3]);
        let mine = habit(&ids, "1111111", Direction::Both);
        assert!(!suits(&stops, &stops_short, &mine));
        assert!(!suits(&stops, &starts_late, &mine));
    }

    #[test]
    fn a_full_trip_still_concerns_me_though_it_does_not_suit_me() {
        let (stops, ids) = line();
        let offer = Offer {
            seats_left: 0,
            ..monday_offer(TripDirection::Outbound, &ids[0], &ids[3])
        };
        let mine = habit(&ids, "1000000", Direction::Both);
        assert!(!suits(&stops, &offer, &mine));
        assert!(concerns(&stops, offer.section, offer.departure_time, &mine));
    }

    #[test]
    fn a_full_trip_does_not_suit_me() {
        let (stops, ids) = line();
        let full = Offer {
            seats_left: 0,
            ..monday_offer(TripDirection::Outbound, &ids[0], &ids[3])
        };
        assert!(!suits(
            &stops,
            &full,
            &habit(&ids, "1111111", Direction::Both)
        ));
    }

    #[test]
    fn a_return_trip_suits_me_only_if_i_also_travel_back() {
        let (stops, ids) = line();
        let back = monday_offer(TripDirection::Return, &ids[3], &ids[0]);
        assert!(suits(
            &stops,
            &back,
            &habit(&ids, "1111111", Direction::Both)
        ));
        assert!(suits(
            &stops,
            &back,
            &habit(&ids, "1111111", Direction::Return)
        ));
        assert!(!suits(
            &stops,
            &back,
            &habit(&ids, "1111111", Direction::Outbound)
        ));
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
