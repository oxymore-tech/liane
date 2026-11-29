//! Tests d'intégration des trajets datés et de leur preuve, contre une vraie base PostgreSQL + PostGIS.
//! Ignorés par défaut : ils exigent `TEST_DATABASE_URL`.

mod common;

use chrono::{Duration, Utc};
use common::{Point, TestApp, unique_name};
use reqwest::StatusCode;
use serde_json::{Value, json};

fn in_minutes(minutes: i64) -> String {
    (Utc::now() + Duration::minutes(minutes)).to_rfc3339()
}

fn trip_input(minutes: i64, direction: &str, seat_count: i32) -> Value {
    json!({ "departure_time": in_minutes(minutes), "direction": direction, "seat_count": seat_count })
}

fn gesture_at(kind: &str, point: &Point) -> Value {
    json!({ "kind": kind, "position": { "lat": point.lat, "lng": point.lng, "accuracy_meters": 15.0 } })
}

fn gesture_without_position(kind: &str, status: &str) -> Value {
    json!({ "kind": kind, "position_status": status })
}

async fn propose(app: &TestApp, liane_id: &str, driver: &str, input: Value) -> Value {
    let (status, trip) = app
        .post(&format!("/liane/{liane_id}/trip"), Some(driver), input)
        .await;
    assert_eq!(status, StatusCode::OK, "{trip}");
    trip
}

async fn gesture(app: &TestApp, trip_id: &str, token: &str, body: Value) -> (StatusCode, Value) {
    app.post(&format!("/trip/{trip_id}/gesture"), Some(token), body)
        .await
}

async fn phone_of(app: &TestApp, user_id: &str) -> String {
    sqlx::query_scalar(r#"SELECT phone FROM "user" WHERE id = $1::uuid"#)
        .bind(user_id)
        .fetch_one(&app.db)
        .await
        .expect("téléphone")
}

fn passenger<'a>(trip: &'a Value, user_id: &str) -> &'a Value {
    trip["passengers"]
        .as_array()
        .expect("passagers")
        .iter()
        .find(|passenger| passenger["user"]["id"] == user_id)
        .expect("passager inscrit")
}

/// Une coordonnée relue en JSON peut différer de la dernière décimale.
fn is_close(value: &Value, expected: f64) -> bool {
    (value.as_f64().expect("nombre") - expected).abs() < 1e-9
}

/// Le schéma officiel du corps de `POST /journeys` (registre de preuve de covoiturage, API v3.4) : voir `tests/rpc/README.md`.
fn registry_schema() -> jsonschema::Validator {
    let schema: Value = serde_json::from_str(include_str!("rpc/journey-create.v3.4.schema.json"))
        .expect("schéma du registre");
    jsonschema::options()
        .should_validate_formats(true)
        .build(&schema)
        .expect("schéma du registre utilisable")
}

fn assert_valid_for_registry(schema: &jsonschema::Validator, journey: &Value) {
    let errors: Vec<String> = schema
        .iter_errors(journey)
        .map(|error| format!("{} : {error}", error.instance_path()))
        .collect();
    assert!(
        errors.is_empty(),
        "export refusé par le schéma du registre : {errors:#?}\n{journey:#}"
    );
}

fn has_id(list: &Value, id: &Value) -> bool {
    list.as_array()
        .expect("liste")
        .iter()
        .any(|item| &item["id"] == id)
}

#[tokio::test]
#[ignore = "exige TEST_DATABASE_URL"]
async fn a_driver_and_two_passengers_prove_their_trip_at_class_c_and_b() {
    let app = TestApp::spawn().await;
    let admin = app.admin_token().await;
    let points = app.points(4).await;
    let (a, b, c, d) = (&points[0], &points[1], &points[2], &points[3]);
    let liane = app
        .create_liane(&admin, &unique_name("Trajets"), &[a, b, c, d])
        .await;
    let liane_id = liane["id"].as_str().unwrap();
    let distance_of = |index: usize| liane["stop_distances"][index].as_i64().unwrap();

    let (driver, driver_id) = app.new_member("Denis", liane_id, a, d).await;
    let (paula, paula_id) = app.new_member("Paula", liane_id, b, d).await;
    let (bob, bob_id) = app.new_member("Bob", liane_id, a, c).await;
    let (tom, _) = app.new_member("Tom", liane_id, a, d).await;
    let (outsider, _) = app.new_user("Olga").await;
    let driver_device = app.subscribe_device(&driver).await;
    let paula_device = app.subscribe_device(&paula).await;

    let trips_path = format!("/liane/{liane_id}/trip");
    let (status, _) = app
        .post(&trips_path, None, trip_input(10, "Outbound", 2))
        .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    let (status, _) = app
        .post(&trips_path, Some(&outsider), trip_input(10, "Outbound", 2))
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    for refused in [
        trip_input(10, "Outbound", 0),
        trip_input(10, "Outbound", 9),
        trip_input(-30, "Outbound", 2),
        trip_input(100 * 24 * 60, "Outbound", 2),
        json!({ "departure_time": in_minutes(10), "direction": "Outbound", "seat_count": 2,
                "from_stop_id": d.id, "to_stop_id": a.id }),
    ] {
        let (status, _) = app.post(&trips_path, Some(&driver), refused).await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
    }

    let trip = propose(&app, liane_id, &driver, trip_input(10, "Outbound", 2)).await;
    let trip_id = trip["id"].as_str().unwrap();
    assert_eq!(trip["state"], "Planned");
    assert_eq!(trip["my_role"], "Driver");
    assert_eq!(trip["from_stop"]["id"], a.id.to_string());
    assert_eq!(trip["to_stop"]["id"], d.id.to_string());
    assert_eq!(trip["distance_meters"], distance_of(3));
    assert_eq!(trip["seats_left"], 2);
    assert_eq!(trip["next_gesture"], "Start");
    let announced = app.pushes.expect(&paula_device, "Nouveau trajet").await;
    assert!(announced.body.contains("Denis T. propose un trajet"));
    assert_eq!(announced.url, format!("/trajet/{trip_id}"));
    app.pushes.settle().await;
    assert!(app.pushes.sent_to(&driver_device).is_empty());

    let (status, upcoming) = app.get(&trips_path, Some(&paula)).await;
    assert_eq!(status, StatusCode::OK);
    assert!(has_id(&upcoming, &trip["id"]));
    assert!(upcoming[0]["my_role"].is_null());
    let (status, _) = app.get(&trips_path, Some(&outsider)).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let (status, _) = app.get(&trips_path, None).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    let trip_path = format!("/trip/{trip_id}");
    let (status, _) = app.get(&trip_path, Some(&outsider)).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let (status, _) = app.get(&trip_path, None).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    let booking = format!("/trip/{trip_id}/passenger");
    let (status, _) = app.post(&booking, Some(&outsider), json!({})).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let (status, refusal) = app.post(&booking, Some(&driver), json!({})).await;
    assert_eq!(
        (status, refusal),
        (StatusCode::CONFLICT, json!("DriverCannotBook"))
    );
    let (status, _) = app
        .post(
            &booking,
            Some(&bob),
            json!({ "from_stop_id": d.id, "to_stop_id": a.id }),
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    let (status, booked) = app
        .call(reqwest::Method::POST, &booking, Some(&paula), None)
        .await;
    assert_eq!(status, StatusCode::OK, "{booked}");
    assert_eq!(booked["my_role"], "Passenger");
    assert_eq!(
        passenger(&booked, &paula_id)["from_stop"]["id"],
        b.id.to_string()
    );
    assert_eq!(
        passenger(&booked, &paula_id)["to_stop"]["id"],
        d.id.to_string()
    );
    assert!(booked["next_gesture"] == "Start");
    let joined = app
        .pushes
        .expect(&driver_device, "Un passager de plus")
        .await;
    assert!(joined.body.contains("Paula T. a réservé une place"));

    let (status, booked) = app
        .post(
            &booking,
            Some(&bob),
            json!({ "from_stop_id": a.id, "to_stop_id": c.id }),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{booked}");
    assert_eq!(booked["seats_left"], 0);
    let (status, refusal) = app.post(&booking, Some(&paula), json!({})).await;
    assert_eq!(
        (status, refusal),
        (StatusCode::CONFLICT, json!("AlreadyBooked"))
    );
    let (status, refusal) = app.post(&booking, Some(&tom), json!({})).await;
    assert_eq!((status, refusal), (StatusCode::CONFLICT, json!("TripFull")));

    assert_eq!(
        passenger(&booked, &paula_id)["distance_meters"],
        distance_of(3) - distance_of(1)
    );

    let (status, _) = gesture(&app, trip_id, &outsider, gesture_at("Start", a)).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let (status, _) = gesture(&app, trip_id, &tom, gesture_at("Start", a)).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let (status, refusal) = gesture(&app, trip_id, &paula, gesture_at("End", d)).await;
    assert_eq!(
        (status, refusal),
        (StatusCode::CONFLICT, json!("StartFirst"))
    );
    let (status, _) = gesture(
        &app,
        trip_id,
        &driver,
        json!({ "kind": "Start", "position": { "lat": 95.0, "lng": 0.0 } }),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    let (status, started) = gesture(&app, trip_id, &driver, gesture_at("Start", a)).await;
    assert_eq!(status, StatusCode::OK, "{started}");
    assert_eq!(started["state"], "Started");
    assert_eq!(started["next_gesture"], "End");
    assert!(started["driver_started_at"].is_string());
    assert_eq!(started["my_gestures"][0]["position_status"], "Granted");
    assert!(!started.to_string().contains(&a.lat.to_string()));
    let departed = app
        .pushes
        .expect(&paula_device, "Denis T. a démarré le trajet")
        .await;
    assert!(departed.body.contains("Je monte"));

    let (status, refusal) = gesture(&app, trip_id, &driver, gesture_at("Start", a)).await;
    assert_eq!(
        (status, refusal),
        (StatusCode::CONFLICT, json!("AlreadyDone"))
    );
    let (status, refusal) = app.delete(&trip_path, Some(&driver)).await;
    assert_eq!(
        (status, refusal),
        (StatusCode::CONFLICT, json!("TripAlreadyStarted"))
    );
    let (status, refusal) = app.post(&booking, Some(&tom), json!({})).await;
    assert_eq!(
        (status, refusal),
        (StatusCode::CONFLICT, json!("TripClosed"))
    );

    let (status, boarded) = gesture(&app, trip_id, &paula, gesture_at("Start", b)).await;
    assert_eq!(status, StatusCode::OK, "{boarded}");
    assert_eq!(boarded["state"], "Started");
    assert!(passenger(&boarded, &paula_id)["started_at"].is_string());
    let (status, refusal) = app.delete(&booking, Some(&paula)).await;
    assert_eq!(
        (status, refusal),
        (StatusCode::CONFLICT, json!("AlreadyOnBoard"))
    );

    // Bob refuse de donner sa position en montant : son geste est accepté quand même.
    let (status, boarded) = gesture(
        &app,
        trip_id,
        &bob,
        gesture_without_position("Start", "Denied"),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{boarded}");
    assert_eq!(boarded["my_gestures"][0]["position_status"], "Denied");

    let (status, _) = gesture(&app, trip_id, &bob, gesture_at("End", c)).await;
    assert_eq!(status, StatusCode::OK);
    let (status, finished) = gesture(&app, trip_id, &driver, gesture_at("End", d)).await;
    assert_eq!(status, StatusCode::OK, "{finished}");
    assert_eq!(finished["state"], "Finished");
    assert_eq!(finished["is_open"], false);
    assert!(finished["next_gesture"].is_null());
    app.pushes
        .expect(&paula_device, "Denis T. a terminé le trajet")
        .await;

    // Un passager peut encore déclarer sa descente après l'arrivée du conducteur.
    let (status, arrived) = gesture(&app, trip_id, &paula, gesture_at("End", d)).await;
    assert_eq!(status, StatusCode::OK, "{arrived}");
    assert_eq!(passenger(&arrived, &paula_id)["attestation"], "Full");
    assert!(passenger(&arrived, &bob_id)["attestation"].is_null());
    assert!(arrived["next_gesture"].is_null());

    let (_, seen_by_driver) = app.get(&trip_path, Some(&driver)).await;
    assert_eq!(passenger(&seen_by_driver, &paula_id)["attestation"], "Full");
    assert_eq!(
        passenger(&seen_by_driver, &bob_id)["attestation"],
        "Partial"
    );
    let (_, seen_by_bob) = app.get(&trip_path, Some(&bob)).await;
    assert_eq!(passenger(&seen_by_bob, &bob_id)["attestation"], "Partial");
    let (_, seen_by_tom) = app.get(&trip_path, Some(&tom)).await;
    assert!(passenger(&seen_by_tom, &paula_id)["attestation"].is_null());

    let driver_phone = phone_of(&app, &driver_id).await;
    let paula_phone = phone_of(&app, &paula_id).await;
    for seen in [&seen_by_driver, &seen_by_bob, &seen_by_tom] {
        let text = seen.to_string();
        assert!(!text.contains(&driver_phone) && !text.contains(&paula_phone));
        assert!(!text.contains("proof_class") && !text.contains("\"lat\""));
    }

    let (_, mine) = app.get("/trip/mine", Some(&paula)).await;
    assert!(has_id(&mine["past"], &trip["id"]));
    assert!(!has_id(&mine["upcoming"], &trip["id"]));
    let (_, upcoming) = app.get(&trips_path, Some(&paula)).await;
    assert!(!has_id(&upcoming, &trip["id"]));

    let (status, _) = app.get("/trip/admin", Some(&driver)).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let (status, _) = app.get("/trip/admin/export", Some(&driver)).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let (status, _) = app.get("/trip/admin/export", None).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    let (status, all) = app.get("/trip/admin", Some(&admin)).await;
    assert_eq!(status, StatusCode::OK);
    let listed = all
        .as_array()
        .unwrap()
        .iter()
        .find(|item| item["id"] == trip["id"])
        .expect("trajet dans la liste d'administration");
    let proof_of = |user_id: &str| {
        listed["proofs"]
            .as_array()
            .unwrap()
            .iter()
            .find(|proof| proof["passenger"]["id"] == user_id)
            .expect("preuve du passager")
    };
    assert_eq!(proof_of(&paula_id)["proof_class"], "C");
    assert_eq!(
        proof_of(&paula_id)["proof_detail"]["driver"]["attested"],
        true
    );
    assert_eq!(
        proof_of(&paula_id)["proof_detail"]["passenger"]["attested"],
        true
    );
    assert_eq!(proof_of(&bob_id)["proof_class"], "B");
    let bob_detail = &proof_of(&bob_id)["proof_detail"];
    assert_eq!(bob_detail["passenger"]["attested"], false);
    assert_eq!(
        bob_detail["passenger"]["start"]["position_status"],
        "Denied"
    );
    assert_eq!(bob_detail["passenger"]["end"]["position_status"], "Granted");
    assert!(!listed.to_string().contains(&paula_phone));

    let (status, export) = app.get("/trip/admin/export", Some(&admin)).await;
    assert_eq!(status, StatusCode::OK);
    let exported: Vec<&Value> = export
        .as_array()
        .unwrap()
        .iter()
        .filter(|item| item["liane"]["trip_id"] == trip["id"])
        .collect();
    assert_eq!(exported.len(), 2);
    assert!(
        !export.to_string().contains(&paula_phone) && !export.to_string().contains(&driver_phone),
        "aucun numéro complet ne sort de l'export"
    );

    // Chaque couple est un corps valide pour POST /journeys du registre (schéma officiel v3.4).
    let schema = registry_schema();
    for item in &exported {
        assert_eq!(item["missing"], json!([]));
        assert_valid_for_registry(&schema, &item["journey"]);
    }

    let item = exported
        .iter()
        .find(|item| item["liane"]["passenger_id"] == paula_id)
        .expect("couple conducteur / Paula");
    let journey = &item["journey"];
    assert_eq!(journey["operator_class"], "C");
    assert_eq!(
        journey["operator_journey_id"],
        format!("{}{}", trip_id.replace('-', ""), paula_id.replace('-', ""))
    );
    assert_eq!(journey["operator_trip_id"], trip_id);
    assert_eq!(journey["incentives"], json!([]));
    for (occupant, id, phone) in [
        ("driver", &driver_id, &driver_phone),
        ("passenger", &paula_id, &paula_phone),
    ] {
        let identity = &journey[occupant]["identity"];
        assert_eq!(identity["operator_user_id"], id.as_str());
        assert_eq!(identity["phone_trunc"], phone[..phone.len() - 2]);
        assert_eq!(
            identity["identity_key"],
            api::user::identity::identity_key(phone, "Test")
        );
        assert!(identity.get("phone").is_none());
    }
    assert_eq!(journey["distance"], distance_of(3) - distance_of(1));
    assert!(is_close(&journey["start"]["lat"], b.lat));
    assert!(is_close(&journey["start"]["lon"], b.lng));
    assert!(is_close(&journey["end"]["lat"], d.lat));
    let datetime = journey["start"]["datetime"].as_str().unwrap();
    assert!(
        datetime.len() == 20 && datetime.ends_with('Z'),
        "{datetime}"
    );
    assert_eq!(journey["driver"]["revenue"], 0);
    assert_eq!(journey["passenger"]["contribution"], 0);
    assert_eq!(journey["passenger"]["seats"], 1);
    assert_eq!(item["liane"]["start_time_source"], "PassengerGesture");
    assert_eq!(item["liane"]["start_position_source"], "PassengerGesture");
    assert!(is_close(&item["liane"]["driver"]["start"]["lat"], a.lat));
    assert!(is_close(&item["liane"]["driver"]["end"]["lon"], d.lng));

    // Le schéma est réellement appliqué : il refuse un champ inconnu, un identifiant avec tirets, un numéro complet.
    let mut with_extra_field = journey.clone();
    with_extra_field["liane"] = json!({});
    assert!(!schema.is_valid(&with_extra_field));
    let mut with_dashes = journey.clone();
    with_dashes["operator_journey_id"] = json!(trip_id);
    assert!(!schema.is_valid(&with_dashes));
    let mut without_identity_key = journey.clone();
    without_identity_key["driver"]["identity"]
        .as_object_mut()
        .unwrap()
        .remove("identity_key");
    assert!(!schema.is_valid(&without_identity_key));
    let mut with_untruncated_phone = journey.clone();
    with_untruncated_phone["passenger"]["identity"]["phone_trunc"] = json!("0612345678");
    assert!(!schema.is_valid(&with_untruncated_phone));

    let (_, only_c) = app.get("/trip/admin/export?class=C", Some(&admin)).await;
    let classes: Vec<&Value> = only_c
        .as_array()
        .unwrap()
        .iter()
        .filter(|item| item["liane"]["trip_id"] == trip["id"])
        .map(|item| &item["journey"]["operator_class"])
        .collect();
    assert_eq!(classes, [&json!("C")]);
}

#[tokio::test]
#[ignore = "exige TEST_DATABASE_URL"]
async fn gestures_are_refused_outside_the_time_window_and_on_canceled_trips() {
    let app = TestApp::spawn().await;
    let admin = app.admin_token().await;
    let points = app.points(3).await;
    let (a, b, c) = (&points[0], &points[1], &points[2]);
    let liane = app
        .create_liane(&admin, &unique_name("Fenêtres"), &[a, b, c])
        .await;
    let liane_id = liane["id"].as_str().unwrap();
    let (driver, _) = app.new_member("Diane", liane_id, a, c).await;
    let (rider, rider_id) = app.new_member("Rémi", liane_id, a, c).await;
    let rider_device = app.subscribe_device(&rider).await;
    let driver_device = app.subscribe_device(&driver).await;

    // Trop tôt : le trajet est demain.
    let tomorrow = propose(&app, liane_id, &driver, trip_input(24 * 60, "Outbound", 3)).await;
    let tomorrow_id = tomorrow["id"].as_str().unwrap();
    assert!(tomorrow["next_gesture"].is_null());
    let (status, refusal) = gesture(&app, tomorrow_id, &driver, gesture_at("Start", a)).await;
    assert_eq!((status, refusal), (StatusCode::CONFLICT, json!("TooEarly")));

    // Inscription puis désinscription : la place est rendue, le conducteur est prévenu.
    let booking = format!("/trip/{tomorrow_id}/passenger");
    let (status, booked) = app.post(&booking, Some(&rider), json!({})).await;
    assert_eq!(status, StatusCode::OK, "{booked}");
    assert_eq!(booked["seats_left"], 2);
    let (_, mine) = app.get("/trip/mine", Some(&rider)).await;
    assert!(has_id(&mine["upcoming"], &tomorrow["id"]));
    let (status, left) = app.delete(&booking, Some(&rider)).await;
    assert_eq!(status, StatusCode::OK, "{left}");
    assert_eq!(left["seats_left"], 3);
    assert!(left["my_role"].is_null());
    app.pushes
        .expect(&driver_device, "Un passager en moins")
        .await;
    let (status, _) = app.delete(&booking, Some(&rider)).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (status, refusal) = gesture(&app, tomorrow_id, &rider, gesture_at("Start", a)).await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{refusal}");

    // Trop tard : quatre heures après l'heure prévue, plus de départ ni d'inscription.
    let (status, _) = app.post(&booking, Some(&rider), json!({})).await;
    assert_eq!(status, StatusCode::OK);
    sqlx::query("UPDATE trip SET departure_time = NOW() - INTERVAL '4 hours' WHERE id = $1::uuid")
        .bind(tomorrow_id)
        .execute(&app.db)
        .await
        .unwrap();
    let (status, refusal) = gesture(&app, tomorrow_id, &driver, gesture_at("Start", a)).await;
    assert_eq!((status, refusal), (StatusCode::CONFLICT, json!("TooLate")));
    let (status, refusal) = gesture(&app, tomorrow_id, &rider, gesture_at("Start", a)).await;
    assert_eq!((status, refusal), (StatusCode::CONFLICT, json!("TooLate")));
    let (_, stale) = app.get(&format!("/trip/{tomorrow_id}"), Some(&rider)).await;
    assert_eq!(stale["is_open"], false);
    let (_, mine) = app.get("/trip/mine", Some(&rider)).await;
    assert!(has_id(&mine["past"], &tomorrow["id"]));
    let (_, upcoming) = app
        .get(&format!("/liane/{liane_id}/trip"), Some(&rider))
        .await;
    assert!(!has_id(&upcoming, &tomorrow["id"]));

    // Arrivée trop tardive : treize heures après l'heure prévue.
    let late = propose(&app, liane_id, &driver, trip_input(5, "Outbound", 3)).await;
    let late_id = late["id"].as_str().unwrap();
    let (status, _) = gesture(&app, late_id, &driver, gesture_at("Start", a)).await;
    assert_eq!(status, StatusCode::OK);
    sqlx::query("UPDATE trip SET departure_time = NOW() - INTERVAL '13 hours' WHERE id = $1::uuid")
        .bind(late_id)
        .execute(&app.db)
        .await
        .unwrap();
    let (status, refusal) = gesture(&app, late_id, &driver, gesture_at("End", c)).await;
    assert_eq!((status, refusal), (StatusCode::CONFLICT, json!("TooLate")));

    // Annulation par le conducteur : les inscrits sont prévenus, plus rien n'est accepté.
    let canceled = propose(&app, liane_id, &driver, trip_input(10, "Outbound", 3)).await;
    let canceled_id = canceled["id"].as_str().unwrap();
    let canceled_path = format!("/trip/{canceled_id}");
    let booking = format!("{canceled_path}/passenger");
    let (status, _) = app.post(&booking, Some(&rider), json!({})).await;
    assert_eq!(status, StatusCode::OK);
    let (status, _) = app.delete(&canceled_path, Some(&rider)).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let (status, after) = app.delete(&canceled_path, Some(&driver)).await;
    assert_eq!(status, StatusCode::OK, "{after}");
    assert_eq!(after["state"], "Canceled");
    assert!(after["next_gesture"].is_null());
    let warned = app.pushes.expect(&rider_device, "Trajet annulé").await;
    assert!(warned.body.contains("Diane T. a annulé le trajet"));

    let (status, refusal) = app.delete(&canceled_path, Some(&driver)).await;
    assert_eq!(
        (status, refusal),
        (StatusCode::CONFLICT, json!("TripCanceled"))
    );
    for token in [&driver, &rider] {
        let (status, refusal) = gesture(&app, canceled_id, token, gesture_at("Start", a)).await;
        assert_eq!(
            (status, refusal),
            (StatusCode::CONFLICT, json!("TripCanceled"))
        );
    }
    let (status, refusal) = app.delete(&booking, Some(&rider)).await;
    assert_eq!(
        (status, refusal),
        (StatusCode::CONFLICT, json!("TripCanceled"))
    );
    let (tom, _) = app.new_member("Tom", liane_id, a, c).await;
    let (status, refusal) = app.post(&booking, Some(&tom), json!({})).await;
    assert_eq!(
        (status, refusal),
        (StatusCode::CONFLICT, json!("TripCanceled"))
    );
    let (_, mine) = app.get("/trip/mine", Some(&rider)).await;
    assert!(has_id(&mine["past"], &canceled["id"]));

    let (_, export) = app.get("/trip/admin/export", Some(&admin)).await;
    assert!(
        !export
            .as_array()
            .unwrap()
            .iter()
            .any(|item| item["liane"]["passenger_id"] == rider_id.as_str()),
        "ni un trajet annulé ni un trajet sans aucun geste ne sont exportés"
    );
}

#[tokio::test]
#[ignore = "exige TEST_DATABASE_URL"]
async fn positions_are_optional_and_checked_for_plausibility_without_blocking() {
    let app = TestApp::spawn().await;
    let admin = app.admin_token().await;
    let points = app.points(4).await;
    let (a, b, c, d) = (&points[0], &points[1], &points[2], &points[3]);
    let liane = app
        .create_liane(&admin, &unique_name("Retour"), &[a, b, c, d])
        .await;
    let liane_id = liane["id"].as_str().unwrap();
    let (driver, _) = app.new_member("Dora", liane_id, a, d).await;
    let (rider, rider_id) = app.new_member("Rose", liane_id, b, c).await;

    // Trajet retour : le tronçon habituel de chacun est pris dans l'autre sens.
    let trip = propose(&app, liane_id, &driver, trip_input(5, "Return", 1)).await;
    let trip_id = trip["id"].as_str().unwrap();
    assert_eq!(trip["from_stop"]["id"], d.id.to_string());
    assert_eq!(trip["to_stop"]["id"], a.id.to_string());
    let booking = format!("/trip/{trip_id}/passenger");
    let (status, _) = app
        .post(
            &booking,
            Some(&rider),
            json!({ "from_stop_id": b.id, "to_stop_id": c.id }),
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let (status, booked) = app.post(&booking, Some(&rider), json!({})).await;
    assert_eq!(status, StatusCode::OK, "{booked}");
    assert_eq!(
        passenger(&booked, &rider_id)["from_stop"]["id"],
        c.id.to_string()
    );
    assert_eq!(
        passenger(&booked, &rider_id)["to_stop"]["id"],
        b.id.to_string()
    );

    // La conductrice déclare son départ à 11 km de l'arrêt prévu, puis son arrivée sans position.
    let (status, started) = gesture(&app, trip_id, &driver, gesture_at("Start", c)).await;
    assert_eq!(status, StatusCode::OK, "{started}");
    let (status, _) = gesture(
        &app,
        trip_id,
        &rider,
        gesture_without_position("Start", "Unavailable"),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let (status, _) = gesture(&app, trip_id, &rider, json!({ "kind": "End" })).await;
    assert_eq!(status, StatusCode::OK);
    let (status, finished) = gesture(
        &app,
        trip_id,
        &driver,
        gesture_without_position("End", "Denied"),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{finished}");
    assert_eq!(passenger(&finished, &rider_id)["attestation"], "None");

    let (_, all) = app.get("/trip/admin", Some(&admin)).await;
    let listed = all
        .as_array()
        .unwrap()
        .iter()
        .find(|item| item["id"] == trip["id"])
        .unwrap();
    let proof = &listed["proofs"][0];
    assert_eq!(proof["proof_class"], "A");
    let detail = &proof["proof_detail"];
    assert_eq!(detail["connection"]["attested"], true);
    assert_eq!(detail["driver"]["attested"], false);
    assert_eq!(detail["driver"]["start"]["far_from_stop"], true);
    assert!(
        detail["driver"]["start"]["distance_to_stop_meters"]
            .as_i64()
            .unwrap()
            > 5_000
    );
    assert_eq!(detail["driver"]["end"]["position_status"], "Denied");
    assert_eq!(
        detail["passenger"]["start"]["position_status"],
        "Unavailable"
    );
    let warnings = detail["warnings"].as_array().unwrap();
    assert!(warnings.contains(&json!("DriverStartFarFromStop")));
    assert!(warnings.contains(&json!("PassengerTripTooShort")));

    let (_, export) = app.get("/trip/admin/export?class=A", Some(&admin)).await;
    let item = export
        .as_array()
        .unwrap()
        .iter()
        .find(|item| item["liane"]["trip_id"] == trip["id"])
        .expect("couple de classe A exporté");
    // Le passager n'a donné aucune position : le registre reçoit celles des arrêts prévus, et l'export le dit.
    let extras = &item["liane"];
    assert!(extras["passenger"]["start"]["lat"].is_null());
    assert!(is_close(&extras["driver"]["start"]["lat"], c.lat));
    assert!(extras["driver"]["end"]["lat"].is_null());
    assert_eq!(extras["start_time_source"], "PassengerGesture");
    assert_eq!(extras["start_position_source"], "PlannedStop");
    assert_eq!(extras["end_position_source"], "PlannedStop");
    let journey = &item["journey"];
    assert_valid_for_registry(&registry_schema(), journey);
    assert_eq!(journey["operator_class"], "A");
    assert!(is_close(&journey["start"]["lat"], c.lat));
    assert!(is_close(&journey["end"]["lon"], b.lng));
}

#[tokio::test]
#[ignore = "exige TEST_DATABASE_URL"]
async fn leaving_a_liane_cancels_planned_trips_and_bookings() {
    let app = TestApp::spawn().await;
    let admin = app.admin_token().await;
    let points = app.points(2).await;
    let (a, b) = (&points[0], &points[1]);
    let liane = app
        .create_liane(&admin, &unique_name("Départ"), &[a, b])
        .await;
    let liane_id = liane["id"].as_str().unwrap();
    let (driver, _) = app.new_member("Dan", liane_id, a, b).await;
    let (rider, rider_id) = app.new_member("Rita", liane_id, a, b).await;
    let (other, _) = app.new_member("Omar", liane_id, a, b).await;
    let rider_device = app.subscribe_device(&rider).await;

    let driven = propose(&app, liane_id, &driver, trip_input(60, "Outbound", 3)).await;
    let other_trip = propose(&app, liane_id, &other, trip_input(90, "Outbound", 3)).await;
    for trip in [&driven, &other_trip] {
        let booking = format!("/trip/{}/passenger", trip["id"].as_str().unwrap());
        let (status, _) = app.post(&booking, Some(&rider), json!({})).await;
        assert_eq!(status, StatusCode::OK);
    }

    // Le conducteur quitte la liane : son trajet est annulé, la passagère prévenue.
    let (status, _) = app
        .delete(&format!("/liane/{liane_id}/membership"), Some(&driver))
        .await;
    assert_eq!(status, StatusCode::OK);
    let (_, after) = app
        .get(
            &format!("/trip/{}", driven["id"].as_str().unwrap()),
            Some(&rider),
        )
        .await;
    assert_eq!(after["state"], "Canceled");
    app.pushes.expect(&rider_device, "Trajet annulé").await;

    // La passagère est exclue : son inscription à l'autre trajet est retirée.
    let (status, _) = app
        .delete(
            &format!("/liane/{liane_id}/member/{rider_id}"),
            Some(&admin),
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    let (_, after) = app
        .get(
            &format!("/trip/{}", other_trip["id"].as_str().unwrap()),
            Some(&other),
        )
        .await;
    assert_eq!(after["state"], "Planned");
    assert_eq!(after["seats_left"], 3);
    assert_eq!(after["passengers"], json!([]));

    // Une liane qui a des trajets ne se supprime pas : on la désactive.
    let (status, _) = app
        .delete(&format!("/liane/{liane_id}"), Some(&admin))
        .await;
    assert_eq!(status, StatusCode::CONFLICT);
}

fn minutes_after_departure(trip: &Value, stop_time: &Value) -> i64 {
    let parse = |value: &Value| {
        chrono::DateTime::parse_from_rfc3339(value.as_str().expect("heure")).expect("heure lisible")
    };
    (parse(&stop_time["time"]) - parse(&trip["departure_time"])).num_minutes()
}

#[tokio::test]
#[ignore = "exige TEST_DATABASE_URL"]
async fn a_trip_tells_when_it_passes_at_each_stop_and_where_the_viewer_boards() {
    let app = TestApp::spawn().await;
    let admin = app.admin_token().await;
    let points = app.points(3).await;
    let (a, b, c) = (&points[0], &points[1], &points[2]);
    let liane = app
        .create_liane(&admin, &unique_name("Passage"), &[a, b, c])
        .await;
    let liane_id = liane["id"].as_str().unwrap();
    let (driver, _) = app.new_member("Denis", liane_id, a, c).await;
    let (paula, _) = app.new_member("Paula", liane_id, b, c).await;

    let without_duration = propose(&app, liane_id, &driver, trip_input(120, "Outbound", 3)).await;
    if liane["duration_seconds"].is_null() {
        assert_eq!(without_duration["stop_times"], json!([]));
    }

    sqlx::query("UPDATE liane SET duration_seconds = 3600 WHERE id = $1::uuid")
        .bind(liane_id)
        .execute(&app.db)
        .await
        .unwrap();
    let distance_of = |index: usize| liane["stop_distances"][index].as_i64().unwrap();
    let expected_minutes_at_b = (3600 * distance_of(1) / distance_of(2) + 30) / 60;

    let trip_id = without_duration["id"].as_str().unwrap();
    let (_, seen_by_driver) = app.get(&format!("/trip/{trip_id}"), Some(&driver)).await;
    let stop_times = seen_by_driver["stop_times"].as_array().unwrap();
    assert_eq!(
        stop_times
            .iter()
            .map(|stop_time| stop_time["stop_id"].clone())
            .collect::<Vec<_>>(),
        vec![json!(a.id), json!(b.id), json!(c.id)]
    );
    assert_eq!(
        stop_times
            .iter()
            .map(|stop_time| minutes_after_departure(&seen_by_driver, stop_time))
            .collect::<Vec<_>>(),
        vec![0, expected_minutes_at_b, 60]
    );
    assert_eq!(seen_by_driver["my_boarding_stop"], Value::Null);

    let (_, listed) = app
        .get(&format!("/liane/{liane_id}/trip"), Some(&paula))
        .await;
    assert_eq!(listed[0]["my_boarding_stop"]["id"], json!(b.id));
    assert_eq!(listed[0]["stop_times"].as_array().unwrap().len(), 3);

    let (status, _) = app
        .post(
            &format!("/trip/{trip_id}/passenger"),
            Some(&paula),
            json!({ "from_stop_id": a.id, "to_stop_id": b.id }),
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    let (_, mine) = app.get("/trip/mine", Some(&paula)).await;
    assert_eq!(mine["upcoming"][0]["my_boarding_stop"]["id"], json!(a.id));

    let back = propose(&app, liane_id, &driver, trip_input(300, "Return", 3)).await;
    assert_eq!(back["stop_times"][0]["stop_id"], json!(c.id));
    let (_, back_for_paula) = app
        .get(
            &format!("/trip/{}", back["id"].as_str().unwrap()),
            Some(&paula),
        )
        .await;
    assert_eq!(back_for_paula["my_boarding_stop"]["id"], json!(c.id));
}

#[tokio::test]
#[ignore = "exige TEST_DATABASE_URL"]
async fn a_visitor_sees_open_trips_without_anybody_named() {
    let app = TestApp::spawn().await;
    let admin = app.admin_token().await;
    let points = app.points(2).await;
    let (a, b) = (&points[0], &points[1]);
    let name = unique_name("Vitrine");
    let liane = app.create_liane(&admin, &name, &[a, b]).await;
    let liane_id = liane["id"].as_str().unwrap();
    let (driver, driver_id) = app.new_member("Denis", liane_id, a, b).await;
    let (paula, paula_id) = app.new_member("Paula", liane_id, a, b).await;
    let (stranger, _) = app.new_user("Sam").await;

    let trip = propose(&app, liane_id, &driver, trip_input(20, "Outbound", 2)).await;
    let trip_id = trip["id"].as_str().unwrap();
    let canceled = propose(&app, liane_id, &driver, trip_input(180, "Outbound", 2)).await;
    let canceled_id = canceled["id"].as_str().unwrap();
    app.delete(&format!("/trip/{canceled_id}"), Some(&driver))
        .await;
    let (status, _) = app
        .post(
            &format!("/trip/{trip_id}/passenger"),
            Some(&paula),
            json!({}),
        )
        .await;
    assert_eq!(status, StatusCode::OK);

    let list_path = format!("/liane/{liane_id}/trip/summary");
    let (status, listed) = app.get(&list_path, None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        listed,
        json!([{
            "id": trip_id,
            "liane": trip["liane"],
            "departure_time": trip["departure_time"],
            "direction": "Outbound",
            "from_stop": trip["from_stop"],
            "to_stop": trip["to_stop"],
            "seats_left": 1,
            "distance_meters": trip["distance_meters"],
            "stop_times": trip["stop_times"],
        }])
    );

    let (status, summary) = app.get(&format!("/trip/{trip_id}/summary"), None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(summary, listed[0]);
    let exposed = format!("{listed}{summary}");
    assert!(!exposed.contains(&driver_id));
    assert!(!exposed.contains(&paula_id));
    assert!(!exposed.contains("Denis"));
    assert!(!exposed.contains("Paula"));

    let (status, _) = app.get(&format!("/trip/{canceled_id}/summary"), None).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (status, _) = app.get(&format!("/trip/{trip_id}"), Some(&stranger)).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let (status, _) = app
        .get(&format!("/liane/{liane_id}/trip"), Some(&stranger))
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN);

    let (status, _) = gesture(&app, trip_id, &driver, gesture_at("Start", a)).await;
    assert_eq!(status, StatusCode::OK);
    let (_, after_departure) = app.get(&list_path, None).await;
    assert_eq!(after_departure, json!([]));
    let (status, _) = app.get(&format!("/trip/{trip_id}/summary"), None).await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    let hidden = propose(&app, liane_id, &driver, trip_input(240, "Outbound", 2)).await;
    let (status, _) = app
        .put(
            &format!("/liane/{liane_id}"),
            Some(&admin),
            json!({ "name": name, "stop_ids": [a.id, b.id], "is_active": false }),
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    let (status, _) = app.get(&list_path, None).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (status, _) = app
        .get(
            &format!("/trip/{}/summary", hidden["id"].as_str().unwrap()),
            None,
        )
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[tokio::test]
#[ignore = "exige TEST_DATABASE_URL"]
async fn my_trips_list_what_is_proposed_in_my_lianes_until_i_take_part() {
    let app = TestApp::spawn().await;
    let admin = app.admin_token().await;
    let points = app.points(2).await;
    let (a, b) = (&points[0], &points[1]);
    let liane = app
        .create_liane(&admin, &unique_name("Proposé"), &[a, b])
        .await;
    let liane_id = liane["id"].as_str().unwrap();
    let (driver, _) = app.new_member("Denis", liane_id, a, b).await;
    let (paula, _) = app.new_member("Paula", liane_id, a, b).await;
    let (stranger, _) = app.new_user("Sam").await;

    let trip = propose(&app, liane_id, &driver, trip_input(120, "Outbound", 2)).await;
    let trip_id = trip["id"].as_str().unwrap();
    let canceled = propose(&app, liane_id, &driver, trip_input(180, "Outbound", 2)).await;
    app.delete(
        &format!("/trip/{}", canceled["id"].as_str().unwrap()),
        Some(&driver),
    )
    .await;

    let proposed_to = |token: String| {
        let app = &app;
        async move { app.get("/trip/mine", Some(&token)).await.1["proposed"].clone() }
    };
    let for_paula = proposed_to(paula.clone()).await;
    assert_eq!(for_paula.as_array().unwrap().len(), 1);
    assert_eq!(for_paula[0]["id"], trip["id"]);
    assert_eq!(for_paula[0]["my_role"], Value::Null);
    assert_eq!(proposed_to(driver.clone()).await, json!([]));
    assert_eq!(proposed_to(stranger).await, json!([]));

    let (status, _) = app
        .post(
            &format!("/trip/{trip_id}/passenger"),
            Some(&paula),
            json!({}),
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(proposed_to(paula.clone()).await, json!([]));
    let (_, mine) = app.get("/trip/mine", Some(&paula)).await;
    assert!(has_id(&mine["upcoming"], &trip["id"]));
}

#[tokio::test]
#[ignore = "exige TEST_DATABASE_URL"]
async fn the_driver_and_the_passengers_are_reminded_once_when_gestures_open() {
    let app = TestApp::spawn().await;
    let admin = app.admin_token().await;
    let points = app.points(2).await;
    let (a, b) = (&points[0], &points[1]);
    let liane = app
        .create_liane(&admin, &unique_name("Rappel"), &[a, b])
        .await;
    let liane_id = liane["id"].as_str().unwrap();
    let (driver, _) = app.new_member("Denis", liane_id, a, b).await;
    let (paula, _) = app.new_member("Paula", liane_id, a, b).await;
    let (bystander, _) = app.new_member("Bob", liane_id, a, b).await;
    let driver_device = app.subscribe_device(&driver).await;
    let paula_device = app.subscribe_device(&paula).await;
    let bystander_device = app.subscribe_device(&bystander).await;

    let trip = propose(&app, liane_id, &driver, trip_input(120, "Outbound", 2)).await;
    let trip_id = trip["id"].as_str().unwrap();
    app.post(
        &format!("/trip/{trip_id}/passenger"),
        Some(&paula),
        json!({}),
    )
    .await;
    let last_minute = propose(&app, liane_id, &driver, trip_input(20, "Outbound", 2)).await;
    let reminded_at = |id: &Value| {
        let id = id.as_str().unwrap().to_string();
        let db = app.db.clone();
        async move {
            sqlx::query_scalar::<_, Option<chrono::DateTime<Utc>>>(
                "SELECT reminded_at FROM trip WHERE id = $1::uuid",
            )
            .bind(id)
            .fetch_one(&db)
            .await
            .unwrap()
        }
    };
    let remind_at = |minutes: i64| {
        api::trip::service::send_due_reminders(
            &app.db,
            &app.notifier,
            Utc::now() + Duration::minutes(minutes),
        )
    };

    remind_at(0).await.unwrap();
    remind_at(80).await.unwrap();
    assert_eq!(reminded_at(&trip["id"]).await, None);
    assert_eq!(reminded_at(&last_minute["id"]).await, None);

    remind_at(95).await.unwrap();
    assert!(reminded_at(&trip["id"]).await.is_some());
    let for_driver = app.pushes.expect(&driver_device, "Départ à").await;
    assert!(for_driver.body.contains("Je démarre"));
    assert_eq!(for_driver.url, format!("/trajet/{trip_id}"));
    let for_paula = app.pushes.expect(&paula_device, "Départ à").await;
    assert!(for_paula.body.contains("Je monte"));

    remind_at(100).await.unwrap();
    app.pushes.settle().await;
    let reminders_of = |device: &str| {
        app.pushes
            .sent_to(device)
            .into_iter()
            .filter(|notification| notification.title.starts_with("Départ à"))
            .count()
    };
    assert_eq!(reminders_of(&driver_device), 1);
    assert_eq!(reminders_of(&paula_device), 1);
    assert_eq!(reminders_of(&bystander_device), 0);
}

fn week_days_around(departure: &Value, ticked: bool) -> String {
    use chrono::Datelike;
    let day = chrono::DateTime::parse_from_rfc3339(departure.as_str().unwrap())
        .unwrap()
        .weekday()
        .num_days_from_monday() as usize;
    // Paris est en avance sur UTC : le jour du départ y est celui d'UTC ou le lendemain.
    let around = [day, (day + 1) % 7];
    (0..7)
        .map(|index| {
            if around.contains(&index) == ticked {
                '1'
            } else {
                '0'
            }
        })
        .collect()
}

#[tokio::test]
#[ignore = "exige TEST_DATABASE_URL"]
async fn a_new_trip_is_pushed_only_to_members_on_their_days_and_section() {
    let app = TestApp::spawn().await;
    let admin = app.admin_token().await;
    let points = app.points(3).await;
    let (a, b, c) = (&points[0], &points[1], &points[2]);
    let liane = app
        .create_liane(&admin, &unique_name("Prévenus"), &[a, b, c])
        .await;
    let liane_id = liane["id"].as_str().unwrap();
    let (driver, _) = app.new_member("Denis", liane_id, a, c).await;
    let departure = json!(in_minutes(120));
    let on_days = week_days_around(&departure, true);
    let off_days = week_days_around(&departure, false);

    let join =
        |name: &'static str, board: &Point, alight: &Point, days: String, way: &'static str| {
            let app = &app;
            let body = common::membership(board, alight, &days, way, false);
            async move {
                let (token, _) = app.new_user(name).await;
                let (status, _) = app
                    .post(&format!("/liane/{liane_id}/membership"), Some(&token), body)
                    .await;
                assert_eq!(status, StatusCode::OK);
                app.subscribe_device(&token).await
            }
        };
    let concerned = join("Olga", a, b, on_days.clone(), "Outbound").await;
    let on_another_day = join("Nina", a, b, off_days, "Both").await;
    let off_section = join("Paula", b, c, on_days.clone(), "Both").await;
    let the_other_way = join("Rita", a, b, on_days, "Return").await;

    let trip = propose(
        &app,
        liane_id,
        &driver,
        json!({
            "departure_time": departure,
            "direction": "Outbound",
            "seat_count": 2,
            "from_stop_id": a.id,
            "to_stop_id": b.id,
        }),
    )
    .await;

    let announced = app.pushes.expect(&concerned, "Nouveau trajet").await;
    assert_eq!(
        announced.url,
        format!("/trajet/{}", trip["id"].as_str().unwrap())
    );
    app.pushes.settle().await;
    assert!(app.pushes.sent_to(&on_another_day).is_empty());
    assert!(app.pushes.sent_to(&off_section).is_empty());
    assert!(app.pushes.sent_to(&the_other_way).is_empty());

    let (_, thread) = app
        .get(&format!("/liane/{liane_id}/message"), Some(&driver))
        .await;
    assert!(
        thread["messages"]
            .as_array()
            .unwrap()
            .iter()
            .any(|message| message["kind"] == "TripProposed")
    );
}

#[tokio::test]
#[ignore = "exige TEST_DATABASE_URL"]
async fn proposed_trips_keep_only_those_on_my_days_covering_my_section_with_a_seat_left() {
    let app = TestApp::spawn().await;
    let admin = app.admin_token().await;
    let points = app.points(3).await;
    let (a, b, c) = (&points[0], &points[1], &points[2]);
    let liane = app
        .create_liane(&admin, &unique_name("Filtre"), &[a, b, c])
        .await;
    let liane_id = liane["id"].as_str().unwrap();
    let (driver, _) = app.new_member("Denis", liane_id, a, c).await;
    let whole = propose(&app, liane_id, &driver, trip_input(120, "Outbound", 1)).await;
    let short = propose(
        &app,
        liane_id,
        &driver,
        json!({
            "departure_time": in_minutes(180),
            "direction": "Outbound",
            "seat_count": 2,
            "from_stop_id": a.id,
            "to_stop_id": b.id,
        }),
    )
    .await;
    let back = propose(&app, liane_id, &driver, trip_input(240, "Return", 2)).await;

    let join =
        |name: &'static str, board: &Point, alight: &Point, days: String, way: &'static str| {
            let app = &app;
            let body = common::membership(board, alight, &days, way, false);
            async move {
                let (token, _) = app.new_user(name).await;
                let (status, _) = app
                    .post(&format!("/liane/{liane_id}/membership"), Some(&token), body)
                    .await;
                assert_eq!(status, StatusCode::OK);
                token
            }
        };
    let on_days = week_days_around(&whole["departure_time"], true);
    let off_days = week_days_around(&whole["departure_time"], false);
    let mine = |token: String| {
        let app = &app;
        async move { app.get("/trip/mine", Some(&token)).await.1 }
    };
    let ids = |trips: &Value| -> Vec<Value> {
        trips["proposed"]
            .as_array()
            .unwrap()
            .iter()
            .map(|trip| trip["id"].clone())
            .collect()
    };

    let both_ways = mine(join("Paula", b, c, on_days.clone(), "Both").await).await;
    assert_eq!(
        ids(&both_ways),
        vec![whole["id"].clone(), back["id"].clone()]
    );
    assert_eq!(both_ways["unsuited_proposed_count"], 1);

    let outbound_only = mine(join("Olga", a, b, on_days.clone(), "Outbound").await).await;
    assert_eq!(
        ids(&outbound_only),
        vec![whole["id"].clone(), short["id"].clone()]
    );
    assert_eq!(outbound_only["unsuited_proposed_count"], 1);

    let other_days = mine(join("Nina", a, c, off_days, "Both").await).await;
    assert_eq!(ids(&other_days), Vec::<Value>::new());
    assert_eq!(other_days["unsuited_proposed_count"], 3);

    let late = join("Lina", a, c, on_days, "Outbound").await;
    let (status, _) = app
        .post(
            &format!("/trip/{}/passenger", whole["id"].as_str().unwrap()),
            Some(&join("Rita", a, c, "1111111".to_string(), "Both").await),
            json!({}),
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    let once_full = mine(late).await;
    assert_eq!(ids(&once_full), Vec::<Value>::new());
    assert_eq!(once_full["unsuited_proposed_count"], 3);
}

fn request_input(minutes: i64, direction: &str) -> Value {
    json!({ "departure_time": in_minutes(minutes), "direction": direction })
}

#[tokio::test]
#[ignore = "exige TEST_DATABASE_URL"]
async fn a_request_tells_when_a_driver_must_leave_each_stop_to_pass_on_time() {
    let app = TestApp::spawn().await;
    let admin = app.admin_token().await;
    let points = app.points(3).await;
    let (a, b, c) = (&points[0], &points[1], &points[2]);
    let liane = app
        .create_liane(&admin, &unique_name("Décalage"), &[a, b, c])
        .await;
    let liane_id = liane["id"].as_str().unwrap();
    let (paula, _) = app.new_member("Paula", liane_id, b, c).await;
    sqlx::query("UPDATE liane SET duration_seconds = 3600 WHERE id = $1::uuid")
        .bind(liane_id)
        .execute(&app.db)
        .await
        .unwrap();
    let distance_of = |index: usize| liane["stop_distances"][index].as_i64().unwrap();
    let minutes_from_a_to_b = (3600 * distance_of(1) / distance_of(2) + 30) / 60;

    let (status, request) = app
        .post(
            &format!("/liane/{liane_id}/trip_request"),
            Some(&paula),
            request_input(120, "Outbound"),
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    let minutes_at = |stop: &Point| {
        let stop_time = request["stop_times"]
            .as_array()
            .unwrap()
            .iter()
            .find(|stop_time| stop_time["stop_id"] == stop.id.to_string())
            .expect("heure de passage");
        minutes_after_departure(&request, stop_time)
    };
    assert_eq!(minutes_at(b), 0);
    assert_eq!(minutes_at(a), -minutes_from_a_to_b);
    assert_eq!(minutes_at(c), 60 - minutes_from_a_to_b);
}

#[tokio::test]
#[ignore = "exige TEST_DATABASE_URL"]
async fn a_member_asks_for_a_trip_and_a_driver_answers_by_proposing_one() {
    let app = TestApp::spawn().await;
    let admin = app.admin_token().await;
    let points = app.points(3).await;
    let (a, b, c) = (&points[0], &points[1], &points[2]);
    let liane = app
        .create_liane(&admin, &unique_name("Demande"), &[a, b, c])
        .await;
    let liane_id = liane["id"].as_str().unwrap();
    let (driver, _) = app.new_member("Denis", liane_id, a, c).await;
    let (paula, paula_id) = app.new_member("Paula", liane_id, b, c).await;
    let (walker, _) = app.new_user("Nora").await;
    let (status, _) = app
        .post(
            &format!("/liane/{liane_id}/membership"),
            Some(&walker),
            common::membership(a, c, "1111111", "Both", false),
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    let (stranger, _) = app.new_user("Sam").await;
    let driver_device = app.subscribe_device(&driver).await;
    let paula_device = app.subscribe_device(&paula).await;
    let walker_device = app.subscribe_device(&walker).await;
    let requests = format!("/liane/{liane_id}/trip_request");
    let trips = format!("/liane/{liane_id}/trip");

    let (status, _) = app
        .post(&requests, Some(&stranger), request_input(120, "Outbound"))
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let (status, _) = app
        .post(&requests, Some(&paula), request_input(-30, "Outbound"))
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let (status, _) = app
        .post(
            &requests,
            Some(&paula),
            json!({ "departure_time": in_minutes(120), "direction": "Outbound", "from_stop_id": c.id, "to_stop_id": b.id }),
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    let (status, request) = app
        .post(&requests, Some(&paula), request_input(120, "Outbound"))
        .await;
    assert_eq!(status, StatusCode::OK, "{request}");
    let request_id = request["id"].as_str().unwrap();
    assert_eq!(request["from_stop"]["id"], json!(b.id));
    assert_eq!(request["to_stop"]["id"], json!(c.id));
    assert_eq!(request["user"]["id"], paula_id);
    assert_eq!(request["is_mine"], true);

    let (status, _) = app.get(&requests, Some(&stranger)).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let (_, seen_by_driver) = app.get(&requests, Some(&driver)).await;
    assert_eq!(seen_by_driver.as_array().unwrap().len(), 1);
    assert_eq!(seen_by_driver[0]["id"], request["id"]);
    assert_eq!(seen_by_driver[0]["is_mine"], false);

    let (_, thread) = app
        .get(&format!("/liane/{liane_id}/message"), Some(&driver))
        .await;
    let announced = thread["messages"]
        .as_array()
        .unwrap()
        .iter()
        .find(|message| message["kind"] == "TripRequested")
        .expect("demande annoncée dans le fil");
    assert_eq!(announced["data"]["trip_request_id"], request["id"]);
    assert!(
        announced["text"]
            .as_str()
            .unwrap()
            .starts_with("Paula T. cherche un trajet")
    );
    let asked = app.pushes.expect(&driver_device, "Trajet demandé").await;
    assert_eq!(asked.url, format!("/l/{}", liane["slug"].as_str().unwrap()));

    let answer = |from: &Point, to: &Point| {
        json!({
            "departure_time": in_minutes(110),
            "direction": "Outbound",
            "seat_count": 3,
            "from_stop_id": from.id,
            "to_stop_id": to.id,
            "trip_request_id": request_id,
        })
    };
    let (status, refusal) = app.post(&trips, Some(&driver), answer(a, b)).await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(refusal, "RequestNotCovered");
    let (status, refusal) = app.post(&trips, Some(&paula), answer(b, c)).await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(refusal, "OwnRequest");

    let (status, trip) = app.post(&trips, Some(&driver), answer(a, c)).await;
    assert_eq!(status, StatusCode::OK, "{trip}");
    let (_, after_answer) = app.get(&requests, Some(&paula)).await;
    assert_eq!(after_answer, json!([]));
    let answered = app
        .pushes
        .expect(&paula_device, "Un trajet pour votre demande")
        .await;
    assert_eq!(
        answered.url,
        format!("/trajet/{}", trip["id"].as_str().unwrap())
    );
    let (status, refusal) = app.post(&trips, Some(&driver), answer(a, c)).await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(refusal, "RequestClosed");

    app.pushes.settle().await;
    let titles_of = |device: &str| -> Vec<String> {
        app.pushes
            .sent_to(device)
            .into_iter()
            .map(|notification| notification.title)
            .collect()
    };
    assert!(
        !titles_of(&paula_device)
            .iter()
            .any(|title| title.starts_with("Nouveau trajet"))
    );
    assert!(
        !titles_of(&walker_device)
            .iter()
            .any(|title| title.starts_with("Trajet demandé"))
    );
    assert!(
        titles_of(&walker_device)
            .iter()
            .any(|title| title.starts_with("Nouveau trajet"))
    );

    let (_, second) = app
        .post(&requests, Some(&paula), request_input(300, "Return"))
        .await;
    assert_eq!(second["from_stop"]["id"], json!(c.id));
    let second_path = format!("/trip_request/{}", second["id"].as_str().unwrap());
    let (status, _) = app.delete(&second_path, Some(&driver)).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let (status, _) = app.delete(&second_path, Some(&paula)).await;
    assert_eq!(status, StatusCode::OK);
    let (status, _) = app.delete(&second_path, Some(&paula)).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (_, after_withdrawal) = app.get(&requests, Some(&driver)).await;
    assert_eq!(after_withdrawal, json!([]));

    let (_, third) = app
        .post(&requests, Some(&paula), request_input(400, "Outbound"))
        .await;
    let (status, _) = app
        .delete(&format!("/liane/{liane_id}/membership"), Some(&paula))
        .await;
    assert_eq!(status, StatusCode::OK);
    let (_, after_leaving) = app.get(&requests, Some(&driver)).await;
    assert_eq!(after_leaving, json!([]));
    let is_withdrawn: bool =
        sqlx::query_scalar("SELECT withdrawn_at IS NOT NULL FROM trip_request WHERE id = $1::uuid")
            .bind(third["id"].as_str().unwrap())
            .fetch_one(&app.db)
            .await
            .unwrap();
    assert!(is_withdrawn);
}
