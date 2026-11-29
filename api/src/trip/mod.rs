use axum::Router;
use axum::routing::{get, post};

use crate::trip::handler::{
    book, cancel, create, export, get_one, get_summary, list_for_admin, list_mine, list_of_liane,
    list_summaries_of_liane, record_gesture,
};

mod handler;
mod line;
pub mod model;
mod proof;
mod rules;
pub mod service;

/// Routes montées sous `/api/liane`, réservées aux membres de la liane, sauf `/{id}/trip/summary`
/// (trajets ouverts à l'inscription, sans aucune personne), publique.
pub fn liane_trip_router() -> Router {
    Router::new()
        .route("/{id}/trip", get(list_of_liane).post(create))
        .route("/{id}/trip/summary", get(list_summaries_of_liane))
}

/// `/admin` (trajets avec leur preuve) et `/admin/export` (couples conducteur/passager au format du
/// registre de preuve de covoiturage, sans numéro de téléphone complet) sont réservées aux administrateurs.
/// `/{id}/summary` est publique et ne nomme personne. Les autres demandent un compte ; le détail d'un
/// trajet n'est visible que des membres de sa liane.
pub fn trip_router() -> Router {
    Router::new()
        .route("/mine", get(list_mine))
        .route("/admin", get(list_for_admin))
        .route("/admin/export", get(export))
        .route("/{id}", get(get_one).delete(cancel))
        .route("/{id}/summary", get(get_summary))
        .route("/{id}/passenger", post(book).delete(handler::unbook))
        .route("/{id}/gesture", post(record_gesture))
}
