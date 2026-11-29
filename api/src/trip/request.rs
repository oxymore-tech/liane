//! Demandes de trajet : un membre dit ce qu'il cherche, un conducteur y répond en proposant un trajet.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use sqlx::{FromRow, PgPool};
use uuid::Uuid;

use crate::auth::model::AuthUser;
use crate::error::{AppError, Result};
use crate::fr_time::day_and_time;
use crate::liane;
use crate::message;
use crate::message::model::{MessageContent, TripRequestReference};
use crate::notification::Notifier;
use crate::notification::push::PushNotification;
use crate::trip::line::{self, Line, Section, StopOnLine};
use crate::trip::model::{StopTime, TripDirection, TripStop, TripUser};
use crate::trip::rules::{self, Refusal};
use crate::trip::service::{
    find_lines, find_stops, is_public_liane, member_section, pseudo, refused, section_distance,
};

/// Par défaut, le tronçon de l'adhésion du demandeur, dans le sens demandé.
#[derive(Debug, Deserialize)]
pub struct TripRequestInput {
    pub departure_time: DateTime<Utc>,
    pub direction: TripDirection,
    #[serde(default)]
    pub from_stop_id: Option<Uuid>,
    #[serde(default)]
    pub to_stop_id: Option<Uuid>,
}

/// Une demande ouverte : son heure n'est pas passée, elle n'est pas retirée, aucun trajet n'y répond.
#[derive(Debug, Serialize)]
pub struct TripRequest {
    pub id: Uuid,
    pub liane_id: Uuid,
    pub user: TripUser,
    pub departure_time: DateTime<Utc>,
    pub direction: TripDirection,
    pub from_stop: TripStop,
    pub to_stop: TripStop,
    pub is_mine: bool,
    pub stop_times: Vec<StopTime>,
}

#[derive(Debug, FromRow)]
struct TripRequestRow {
    id: Uuid,
    liane_id: Uuid,
    user_id: Uuid,
    pseudo: Option<String>,
    departure_time: DateTime<Utc>,
    direction: TripDirection,
    from_id: Uuid,
    from_label: String,
    from_city: String,
    to_id: Uuid,
    to_label: String,
    to_city: String,
}

/// Ce qu'il faut savoir d'une demande pour qu'un trajet y réponde.
#[derive(Debug)]
pub struct AnsweredRequest {
    pub id: Uuid,
    pub user_id: Uuid,
}

const OPEN: &str =
    "r.withdrawn_at IS NULL AND r.answered_by_trip_id IS NULL AND r.departure_time > NOW()";

const REQUEST_COLUMNS: &str = r#"
    r.id,
    r.liane_id,
    r.user_id,
    u.pseudo,
    r.departure_time,
    r.direction,
    origin.id AS from_id,
    origin.label AS from_label,
    origin.city AS from_city,
    destination.id AS to_id,
    destination.label AS to_label,
    destination.city AS to_city
"#;

const REQUEST_JOINS: &str = r#"
    INNER JOIN "user" u ON u.id = r.user_id
    INNER JOIN rallying_point origin ON origin.id = r.from_rp_id
    INNER JOIN rallying_point destination ON destination.id = r.to_rp_id
"#;

pub async fn create(
    db: &PgPool,
    notifier: &Notifier,
    requester: &AuthUser,
    liane_id: &Uuid,
    input: &TripRequestInput,
) -> Result<TripRequest> {
    if !is_public_liane(db, liane_id).await? {
        return Err(AppError::NotFound);
    }
    let (default_from, default_to) =
        member_section(db, liane_id, &requester.id, input.direction).await?;
    if !rules::is_valid_departure(input.departure_time, Utc::now()) {
        return Err(AppError::BadRequest);
    }
    let from = input.from_stop_id.unwrap_or(default_from);
    let to = input.to_stop_id.unwrap_or(default_to);
    let stops = find_stops(db, liane_id).await?;
    section_distance(&stops, input.direction, &from, &to).ok_or(AppError::BadRequest)?;

    let id: Uuid = sqlx::query_scalar(
        r#"
            INSERT INTO trip_request (liane_id, user_id, departure_time, direction, from_rp_id, to_rp_id)
            VALUES ($1, $2, $3, $4, $5, $6)
            RETURNING id
        "#,
    )
    .bind(liane_id)
    .bind(requester.id)
    .bind(input.departure_time)
    .bind(input.direction)
    .bind(from)
    .bind(to)
    .fetch_one(db)
    .await?;

    let request = find_open(db, &id, &requester.id)
        .await?
        .ok_or(AppError::NotFound)?;
    announce(db, notifier, &request).await?;
    Ok(request)
}

/// Demandes ouvertes d'une liane, réservées à ses membres (et aux administrateurs).
pub async fn list_open_of_liane(
    db: &PgPool,
    liane_id: &Uuid,
    viewer: &AuthUser,
) -> Result<Vec<TripRequest>> {
    if !viewer.is_admin && !liane::is_member(db, liane_id, &viewer.id).await? {
        return Err(AppError::Forbidden);
    }
    let rows = sqlx::query_as::<_, TripRequestRow>(&format!(
        r#"
            SELECT {REQUEST_COLUMNS}
            FROM trip_request r
            {REQUEST_JOINS}
            WHERE r.liane_id = $1 AND {OPEN}
            ORDER BY r.departure_time, r.id
        "#
    ))
    .bind(liane_id)
    .fetch_all(db)
    .await?;
    let line = find_line(db, liane_id).await?;
    Ok(rows
        .into_iter()
        .map(|row| to_request(row, &viewer.id, &line))
        .collect())
}

/// Seul son auteur retire une demande, tant qu'elle est ouverte.
pub async fn withdraw(db: &PgPool, id: &Uuid, author: &AuthUser) -> Result<()> {
    let request = find_open(db, id, &author.id)
        .await?
        .ok_or(AppError::NotFound)?;
    if !request.is_mine {
        return Err(AppError::Forbidden);
    }
    sqlx::query("UPDATE trip_request SET withdrawn_at = NOW() WHERE id = $1")
        .bind(id)
        .execute(db)
        .await?;
    Ok(())
}

/// Un membre qui quitte la liane n'y cherche plus de trajet.
pub async fn withdraw_all_of_member(db: &PgPool, liane_id: &Uuid, user_id: &Uuid) -> Result<()> {
    sqlx::query(
        r#"
            UPDATE trip_request
            SET withdrawn_at = NOW()
            WHERE liane_id = $1
              AND user_id = $2
              AND withdrawn_at IS NULL
              AND answered_by_trip_id IS NULL
        "#,
    )
    .bind(liane_id)
    .bind(user_id)
    .execute(db)
    .await?;
    Ok(())
}

/// Vérifie qu'un trajet peut répondre à une demande : elle est ouverte, d'un autre membre de la même
/// liane, dans le même sens, et le trajet couvre son tronçon.
pub async fn check_answer(
    db: &PgPool,
    id: &Uuid,
    liane_id: &Uuid,
    driver_id: &Uuid,
    stops: &[StopOnLine],
    trip: Section<'_>,
) -> Result<AnsweredRequest> {
    let request = find_open(db, id, driver_id)
        .await?
        .filter(|request| &request.liane_id == liane_id)
        .ok_or(refused(Refusal::RequestClosed))?;
    if request.is_mine {
        return Err(refused(Refusal::OwnRequest));
    }
    let is_covered = request.direction == trip.direction
        && line::is_within(stops, trip, &request.from_stop.id, &request.to_stop.id);
    if !is_covered {
        return Err(refused(Refusal::RequestNotCovered));
    }
    Ok(AnsweredRequest {
        id: request.id,
        user_id: request.user.id,
    })
}

/// Vrai si la demande était encore ouverte : un seul trajet y répond.
pub async fn mark_answered(db: &PgPool, id: &Uuid, trip_id: &Uuid) -> Result<bool> {
    let answered = sqlx::query(
        r#"
            UPDATE trip_request
            SET answered_by_trip_id = $2
            WHERE id = $1
              AND withdrawn_at IS NULL
              AND answered_by_trip_id IS NULL
        "#,
    )
    .bind(id)
    .bind(trip_id)
    .execute(db)
    .await?;
    Ok(answered.rows_affected() > 0)
}

async fn find_open(db: &PgPool, id: &Uuid, viewer_id: &Uuid) -> Result<Option<TripRequest>> {
    let row = sqlx::query_as::<_, TripRequestRow>(&format!(
        r#"
            SELECT {REQUEST_COLUMNS}
            FROM trip_request r
            {REQUEST_JOINS}
            WHERE r.id = $1 AND {OPEN}
        "#
    ))
    .bind(id)
    .fetch_optional(db)
    .await?;
    let Some(row) = row else {
        return Ok(None);
    };
    let line = find_line(db, &row.liane_id).await?;
    Ok(Some(to_request(row, viewer_id, &line)))
}

async fn find_line(db: &PgPool, liane_id: &Uuid) -> Result<Line> {
    Ok(find_lines(db, &[*liane_id])
        .await?
        .remove(liane_id)
        .unwrap_or_default())
}

fn to_request(row: TripRequestRow, viewer_id: &Uuid, line: &Line) -> TripRequest {
    TripRequest {
        stop_times: line::stop_times_through(line, row.direction, &row.from_id, row.departure_time),
        id: row.id,
        liane_id: row.liane_id,
        is_mine: &row.user_id == viewer_id,
        user: TripUser {
            id: row.user_id,
            pseudo: row.pseudo,
        },
        departure_time: row.departure_time,
        direction: row.direction,
        from_stop: TripStop {
            id: row.from_id,
            label: row.from_label,
            city: row.from_city,
        },
        to_stop: TripStop {
            id: row.to_id,
            label: row.to_label,
            city: row.to_city,
        },
    }
}

/// Dans le fil de la liane, et en notification aux membres qui peuvent conduire.
async fn announce(db: &PgPool, notifier: &Notifier, request: &TripRequest) -> Result<()> {
    let text = format!(
        "{} cherche un trajet {} → {}, {}",
        pseudo(&request.user),
        request.from_stop.name(),
        request.to_stop.name(),
        day_and_time(request.departure_time)
    );
    let content = MessageContent::TripRequested(TripRequestReference {
        trip_request_id: request.id,
        departure_time: request.departure_time,
    });
    message::service::post_event(
        db,
        notifier,
        &request.liane_id,
        &request.user.id,
        &content,
        &text,
    )
    .await?;

    let label = liane::find_label(db, &request.liane_id).await?;
    notifier.push(
        db,
        liane::find_driver_ids_except(db, &request.liane_id, &request.user.id).await?,
        PushNotification {
            title: format!("Trajet demandé · {}", label.name),
            body: text,
            url: format!("/l/{}", label.slug),
            tag: format!("trip-request-{}", request.id),
        },
    );
    Ok(())
}
