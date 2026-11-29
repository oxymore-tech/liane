use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use sqlx::FromRow;
use sqlx::types::Json;
use uuid::Uuid;

use crate::trip::proof::ProofDetail;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, sqlx::Type)]
#[sqlx(type_name = "VARCHAR")]
#[sqlx(rename_all = "PascalCase")]
pub enum TripDirection {
    Outbound,
    Return,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, sqlx::Type)]
#[sqlx(type_name = "VARCHAR")]
#[sqlx(rename_all = "PascalCase")]
pub enum TripState {
    Planned,
    Started,
    Finished,
    Canceled,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum TripRole {
    Driver,
    Passenger,
}

/// Début (`Start`) ou fin (`End`) du trajet d'un occupant : « Je démarre » / « J'arrive »
/// pour le conducteur, « Je monte » / « Je descends » pour un passager (formulations sans accord en genre).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, sqlx::Type)]
#[sqlx(type_name = "VARCHAR")]
#[sqlx(rename_all = "PascalCase")]
pub enum GestureKind {
    Start,
    End,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, sqlx::Type)]
#[sqlx(type_name = "VARCHAR")]
#[sqlx(rename_all = "PascalCase")]
pub enum PositionStatus {
    Granted,
    Denied,
    Unavailable,
}

/// Classe de preuve d'un couple conducteur/passager au sens du registre de preuve de covoiturage.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, sqlx::Type,
)]
#[sqlx(type_name = "VARCHAR")]
pub enum ProofClass {
    A,
    B,
    C,
}

/// La classe de preuve dite sans jargon à l'utilisateur : `Full` pour C, `Partial` pour B, `None` pour A.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum Attestation {
    Full,
    Partial,
    None,
}

impl From<ProofClass> for Attestation {
    fn from(class: ProofClass) -> Self {
        match class {
            ProofClass::C => Attestation::Full,
            ProofClass::B => Attestation::Partial,
            ProofClass::A => Attestation::None,
        }
    }
}

#[derive(Debug, Deserialize)]
pub struct TripInput {
    pub departure_time: DateTime<Utc>,
    pub direction: TripDirection,
    pub seat_count: i32,
    /// Par défaut, les arrêts de l'adhésion du conducteur, dans le sens du trajet.
    #[serde(default)]
    pub from_stop_id: Option<Uuid>,
    #[serde(default)]
    pub to_stop_id: Option<Uuid>,
    /// La demande de trajet à laquelle ce trajet répond : son auteur est prévenu.
    #[serde(default)]
    pub trip_request_id: Option<Uuid>,
}

/// Par défaut, le tronçon de l'adhésion du passager, ramené à celui du conducteur.
#[derive(Debug, Default, Deserialize)]
pub struct BookingInput {
    #[serde(default)]
    pub from_stop_id: Option<Uuid>,
    #[serde(default)]
    pub to_stop_id: Option<Uuid>,
}

/// Sans `position`, le geste est enregistré quand même ; `position_status` dit pourquoi
/// (`Denied` : refusée, `Unavailable` : pas obtenue).
#[derive(Debug, Deserialize)]
pub struct GestureInput {
    pub kind: GestureKind,
    #[serde(default)]
    pub position: Option<PositionInput>,
    #[serde(default)]
    pub position_status: Option<PositionStatus>,
}

#[derive(Debug, Clone, Copy, Deserialize)]
pub struct PositionInput {
    pub lat: f64,
    pub lng: f64,
    #[serde(default)]
    pub accuracy_meters: Option<f32>,
}

#[derive(Debug, Clone, Serialize)]
pub struct TripStop {
    pub id: Uuid,
    pub label: String,
    pub city: String,
}

impl TripStop {
    pub fn name(&self) -> &str {
        if self.city.is_empty() {
            &self.label
        } else {
            &self.city
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct StopTime {
    pub stop_id: Uuid,
    pub time: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize)]
pub struct TripUser {
    pub id: Uuid,
    pub pseudo: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct TripLiane {
    pub id: Uuid,
    pub name: String,
    pub slug: String,
}

#[derive(Debug, FromRow)]
pub struct TripRow {
    pub id: Uuid,
    pub liane_id: Uuid,
    pub liane_name: String,
    pub liane_slug: String,
    pub driver_id: Uuid,
    pub driver_pseudo: Option<String>,
    pub departure_time: DateTime<Utc>,
    pub direction: TripDirection,
    pub from_id: Uuid,
    pub from_label: String,
    pub from_city: String,
    pub to_id: Uuid,
    pub to_label: String,
    pub to_city: String,
    pub seat_count: i32,
    pub passenger_count: i64,
    pub distance_meters: i32,
    pub state: TripState,
    pub viewer_from_id: Option<Uuid>,
    pub viewer_board_id: Option<Uuid>,
    pub viewer_alight_id: Option<Uuid>,
    pub driver_has_wallet: bool,
}

/// `from_stop` et `to_stop` sont le départ et l'arrivée du conducteur, dans le sens du trajet.
/// `is_open` : le trajet est encore à venir ou en cours (ni terminé, ni annulé, ni périmé).
/// `driver_has_wallet` : le conducteur partage les frais avec les passagers qui ont aussi un porte-monnaie.
/// `stop_times` : heure de passage estimée à chaque arrêt couvert, vide si la durée de la liane est inconnue.
/// `my_boarding_stop` : où monte celui qui consulte, arrêt réservé ou, à défaut, arrêt habituel couvert par le trajet.
#[derive(Debug, Clone, Serialize)]
pub struct Trip {
    pub id: Uuid,
    pub liane: TripLiane,
    pub driver: TripUser,
    pub departure_time: DateTime<Utc>,
    pub direction: TripDirection,
    pub from_stop: TripStop,
    pub to_stop: TripStop,
    pub seat_count: i32,
    pub seats_left: i32,
    pub distance_meters: i32,
    pub state: TripState,
    pub is_open: bool,
    pub my_role: Option<TripRole>,
    pub driver_has_wallet: bool,
    pub stop_times: Vec<StopTime>,
    pub my_boarding_stop: Option<TripStop>,
}

/// Ce qu'un visiteur voit d'un trajet à venir : ni conducteur, ni passager, ni rôle.
#[derive(Debug, Serialize)]
pub struct TripSummary {
    pub id: Uuid,
    pub liane: TripLiane,
    pub departure_time: DateTime<Utc>,
    pub direction: TripDirection,
    pub from_stop: TripStop,
    pub to_stop: TripStop,
    pub seats_left: i32,
    pub distance_meters: i32,
    pub stop_times: Vec<StopTime>,
}

impl From<Trip> for TripSummary {
    fn from(trip: Trip) -> Self {
        TripSummary {
            id: trip.id,
            liane: trip.liane,
            departure_time: trip.departure_time,
            direction: trip.direction,
            from_stop: trip.from_stop,
            to_stop: trip.to_stop,
            seats_left: trip.seats_left,
            distance_meters: trip.distance_meters,
            stop_times: trip.stop_times,
        }
    }
}

/// `proposed` : trajets ouverts à l'inscription dans mes lianes, où je n'ai pas encore de rôle.
#[derive(Debug, Serialize)]
pub struct MyTrips {
    pub upcoming: Vec<Trip>,
    pub proposed: Vec<Trip>,
    pub past: Vec<Trip>,
}

#[derive(Debug, FromRow)]
pub struct PassengerRow {
    pub user_id: Uuid,
    pub pseudo: Option<String>,
    pub from_id: Uuid,
    pub from_label: String,
    pub from_city: String,
    pub to_id: Uuid,
    pub to_label: String,
    pub to_city: String,
    pub distance_meters: i32,
    pub proof_class: Option<ProofClass>,
    pub proof_detail: Option<Json<ProofDetail>>,
}

/// `attestation` n'est renseignée que pour le conducteur, le passager lui-même et un administrateur.
#[derive(Debug, Serialize)]
pub struct TripPassenger {
    pub user: TripUser,
    pub from_stop: TripStop,
    pub to_stop: TripStop,
    pub distance_meters: i32,
    pub started_at: Option<DateTime<Utc>>,
    pub ended_at: Option<DateTime<Utc>>,
    pub attestation: Option<Attestation>,
}

#[derive(Debug, Clone, FromRow)]
pub struct GestureRow {
    pub user_id: Uuid,
    pub kind: GestureKind,
    pub recorded_at: DateTime<Utc>,
    pub position_status: PositionStatus,
    pub accuracy_meters: Option<f32>,
    pub distance_to_stop_meters: Option<i32>,
}

/// Un geste de l'utilisateur qui consulte le trajet. La position elle-même n'est jamais renvoyée.
#[derive(Debug, Serialize)]
pub struct MyGesture {
    pub kind: GestureKind,
    pub recorded_at: DateTime<Utc>,
    pub position_status: PositionStatus,
}

/// Quand les gestes sont acceptés, autour de l'heure de départ prévue.
#[derive(Debug, Serialize)]
pub struct GestureWindow {
    pub start_opens_at: DateTime<Utc>,
    pub start_closes_at: DateTime<Utc>,
    pub end_closes_at: DateTime<Utc>,
}

/// `next_gesture` : le geste que l'utilisateur peut faire maintenant, s'il y en a un.
#[derive(Debug, Serialize)]
pub struct TripDetail {
    #[serde(flatten)]
    pub trip: Trip,
    pub driver_started_at: Option<DateTime<Utc>>,
    pub driver_ended_at: Option<DateTime<Utc>>,
    pub passengers: Vec<TripPassenger>,
    pub my_gestures: Vec<MyGesture>,
    pub next_gesture: Option<GestureKind>,
    pub gesture_window: GestureWindow,
}

#[derive(Debug, Serialize)]
pub struct AdminProof {
    pub passenger: TripUser,
    pub from_stop: TripStop,
    pub to_stop: TripStop,
    pub distance_meters: i32,
    pub proof_class: Option<ProofClass>,
    pub proof_detail: Option<ProofDetail>,
}

#[derive(Debug, Serialize)]
pub struct AdminTrip {
    #[serde(flatten)]
    pub trip: Trip,
    pub proofs: Vec<AdminProof>,
}

#[derive(Debug, Deserialize)]
pub struct ExportQuery {
    pub class: Option<ProofClass>,
}
