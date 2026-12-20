//! Local REST API (`axum`), routes per docs/ai-api.md §2.

use crate::service::{ApiResult, ExportSceneReq, InspectAssetReq, Service, SessionReq, SnapToGroundReq};
use axum::{
    Json, Router,
    body::Bytes,
    extract::{Path, State},
    http::StatusCode,
    response::{IntoResponse, Response},
    routing::{delete, get, patch, post, put},
};
use serde_json::Value;
use std::sync::Arc;

type S = State<Arc<Service>>;

#[derive(serde::Deserialize)]
struct CloneTo {
    new_id: Option<String>,
}

#[derive(serde::Deserialize)]
struct DuplicateTo {
    to: String,
}

#[derive(Default, serde::Deserialize)]
struct StrictOpen {
    #[serde(default)]
    strict: bool,
}

#[derive(Default, serde::Deserialize)]
struct SaveRevision {
    revision: Option<String>,
}

fn reply(r: ApiResult) -> Response {
    match r {
        Ok(v) => Json(v).into_response(),
        Err(e) => (StatusCode::from_u16(e.status).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR), Json(e.body)).into_response(),
    }
}

/// Runs a (possibly GPU-blocking) service call off the async executor.
async fn blocking(svc: Arc<Service>, f: impl FnOnce(&Service) -> ApiResult + Send + 'static) -> Response {
    match tokio::task::spawn_blocking(move || f(&svc)).await {
        Ok(r) => reply(r),
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()).into_response(),
    }
}

#[allow(clippy::result_large_err, reason = "error path only; boxing buys nothing here")]
/// Deserializes the body ourselves so bad JSON returns our structured 400 shape.
fn body<T: serde::de::DeserializeOwned>(v: Option<Json<Value>>) -> Result<T, Response> {
    serde_json::from_value(v.map(|Json(v)| v).unwrap_or(Value::Object(Default::default())))
        .map_err(|e| (StatusCode::BAD_REQUEST, Json(serde_json::json!({ "error": "badRequest", "detail": e.to_string() }))).into_response())
}

#[allow(clippy::result_large_err, reason = "error path only; boxing buys nothing here")]
fn raw_body<T: serde::de::DeserializeOwned>(bytes: Bytes) -> Result<T, Response> {
    let value = if bytes.is_empty() {
        Value::Object(Default::default())
    } else {
        serde_json::from_slice(&bytes)
            .map_err(|e| (StatusCode::BAD_REQUEST, Json(serde_json::json!({ "error": "badRequest", "detail": e.to_string() }))).into_response())?
    };
    serde_json::from_value(value)
        .map_err(|e| (StatusCode::BAD_REQUEST, Json(serde_json::json!({ "error": "badRequest", "detail": e.to_string() }))).into_response())
}

macro_rules! with_body {
    // For a handler that reads fields off the body itself, where the type cannot be inferred from a service method.
    ($v:expr, |$r:ident: $t:ty| $call:expr) => {
        match body::<$t>($v) {
            Ok($r) => $call,
            Err(resp) => resp,
        }
    };
    ($v:expr, |$r:ident| $call:expr) => {
        match body($v) {
            Ok($r) => $call,
            Err(resp) => resp,
        }
    };
}

pub fn router(svc: Arc<Service>) -> Router {
    Router::new()
        .route("/api/v1/assets", get(|State(s): S| async move { reply(s.list_assets()) }))
        .route(
            "/api/v1/assets/import",
            post(|State(s): S, b: Option<Json<Value>>| async move { with_body!(b, |r| blocking(s, move |s| s.import_asset(r)).await) }),
        )
        .route(
            "/api/v1/assets/inspect",
            post(|State(s): S, b: Bytes| async move {
                match raw_body::<InspectAssetReq>(b) {
                    Ok(r) => blocking(s, move |s| s.inspect_asset(r)).await,
                    Err(resp) => resp,
                }
            }),
        )
        .route(
            "/api/v1/assets/{id}/poses/{pose}",
            put(|State(s): S, Path((id, pose)): Path<(String, String)>, b: Option<Json<Value>>| async move { with_body!(b, |r| reply(s.upsert_pose(id, pose, r))) }),
        )
        .route(
            "/api/v1/assets/{id}/rig-profile",
            post(|State(s): S, Path(id): Path<String>| async move { blocking(s, move |s| s.generate_rig_profile(id)).await }),
        )
        .route(
            "/api/v1/rig/fk-check",
            post(|State(s): S, b: Option<Json<Value>>| async move { with_body!(b, |r| blocking(s, move |s| s.check_canonical_fk(r)).await) }),
        )
        .route(
            "/api/v1/canonical/poses/{id}",
            put(|State(s): S, Path(id): Path<String>, b: Option<Json<Value>>| async move { with_body!(b, |r| reply(s.upsert_canonical_pose(id, r))) }),
        )
        .route(
            "/api/v1/canonical/clips/import",
            post(|State(s): S, b: Option<Json<Value>>| async move { with_body!(b, |r| blocking(s, move |s| s.import_canonical_clip(r)).await) }),
        )
        .route(
            "/api/v1/assets/{id}/rebake",
            post(|State(s): S, Path(id): Path<String>, b: Option<Json<Value>>| async move {
                with_body!(b, |r| blocking(s, move |s| s.rebake_character(id, r)).await)
            }),
        )
        .route("/api/v1/characters",get(|State(s):S|async move{reply(s.list_characters())})
            .put(|State(s):S,b:Option<Json<Value>>|async move{with_body!(b,|r|blocking(s,move|s|s.upsert_character(r)).await)}))
        .route("/api/v1/placements/{id}/character",put(|State(s):S,Path(id):Path<String>,b:Option<Json<Value>>|async move{with_body!(b,|r|blocking(s,move|s|s.set_placement_character(id,r)).await)}))
        .route(
            "/api/v1/placements/{id}/asset",
            put(|State(s): S, Path(id): Path<String>, b: Option<Json<Value>>| async move { with_body!(b, |r| reply(s.set_placement_asset(id, r))) }),
        )
        .route(
            "/api/v1/assets/{id}/assembly",
            put(|State(s): S, Path(id): Path<String>, b: Option<Json<Value>>| async move { with_body!(b, |r: Value| reply(s.upsert_assembly(id, r))) }),
        )
        .route(
            "/api/v1/placements/{id}/assembly",
            put(|State(s): S, Path(id): Path<String>, b: Option<Json<Value>>| async move { with_body!(b, |r| reply(s.set_assembly_choice(id, r))) }),
        )
        .route(
            "/api/v1/license-allowlist",
            put(|State(s): S, b: Option<Json<Value>>| async move { with_body!(b, |r| reply(s.set_license_allowlist(r))) }),
        )
        .route("/api/v1/scene", get(|State(s): S| async move { reply(s.get_scene()) }))
        .route("/api/v1/scene/summary", get(|State(s): S| async move { reply(s.get_scene_summary()) }))
        .route("/api/v1/scene/inspect", post(|State(s): S, b: Option<Json<Value>>| async move {
            with_body!(b, |r| reply(s.inspect_scene(r)))
        }))
        .route("/api/v1/scene/load", post(|State(s): S, b: Option<Json<Value>>| async move { with_body!(b, |r| blocking(s, move |s| s.load_scene(r)).await) }))
        .route(
            "/api/v1/placements",
            post(|State(s): S, b: Option<Json<Value>>| async move { with_body!(b, |r| reply(s.add_placement(r))) })
                .delete(|State(s): S, b: Option<Json<Value>>| async move { with_body!(b, |r| reply(s.remove_placements(r))) })
                .patch(|State(s): S, b: Option<Json<Value>>| async move { with_body!(b, |r| reply(s.update_placements(r))) }),
        )
        .route(
            "/api/v1/placements/{id}",
            patch(|State(s): S, Path(id): Path<String>, b: Option<Json<Value>>| async move { with_body!(b, |r| reply(s.update_placement(id, r))) })
                .delete(|State(s): S, Path(id): Path<String>| async move { reply(s.remove_placement(id)) }),
        )
        .route(
            "/api/v1/placements/{id}/snap-to-ground",
            post(|State(s): S, Path(id): Path<String>| async move { blocking(s, move |s| s.snap_to_ground(SnapToGroundReq { id })).await }),
        )
        .route("/api/v1/scene/export", post(|State(s): S, b: Bytes| async move {
            match raw_body::<ExportSceneReq>(b) {
                Ok(r) => blocking(s, move |s| s.export_scene(r)).await,
                Err(resp) => resp,
            }
        }))
        .route("/api/v1/groups", get(|State(s): S| async move { reply(s.list_groups()) }))
        .route(
            "/api/v1/groups/{id}",
            put(|State(s): S, Path(id): Path<String>, b: Option<Json<Value>>| async move { with_body!(b, |r| reply(s.upsert_group(id, r))) })
                .delete(|State(s): S, Path(id): Path<String>, b: Option<Json<Value>>| async move { with_body!(b, |r| reply(s.remove_group(id, r))) }),
        )
        .route("/api/v1/actions", get(|State(s): S| async move { reply(s.list_actions()) }))
        .route(
            "/api/v1/actions/{id}",
            put(|State(s): S, Path(id): Path<String>, b: Option<Json<Value>>| async move { with_body!(b, |r| reply(s.upsert_action(id, r))) })
                .delete(|State(s): S, Path(id): Path<String>| async move { reply(s.remove_action(id)) }),
        )
        // Session routes read and write files (with fsync), so they run off the async executor.
        .route(
            "/api/v1/sessions",
            get(|State(s): S| async move { blocking(s, |s| s.list_sessions()).await })
                .post(|State(s): S, b: Option<Json<Value>>| async move { with_body!(b, |r: SessionReq| blocking(s, move |s| s.new_session(r.name)).await) }),
        )
        .route("/api/v1/sessions/{name}", put(|State(s): S, Path(name): Path<String>, b: Bytes| async move {
            match raw_body::<SaveRevision>(b) {
                Ok(r) => blocking(s, move |s| s.save_session_with_revision(name, r.revision)).await,
                Err(resp) => resp,
            }
        }))
        .route("/api/v1/sessions/{name}/open", post(|State(s): S, Path(name): Path<String>, b: Bytes| async move {
            match raw_body::<StrictOpen>(b) {
                Ok(r) => blocking(s, move |s| s.open_session_with_options(name, r.strict)).await,
                Err(resp) => resp,
            }
        }))
        .route(
            "/api/v1/sessions/{name}/duplicate",
            post(|State(s): S, Path(name): Path<String>, b: Option<Json<Value>>| async move {
                with_body!(b, |r: DuplicateTo| blocking(s, move |s| s.duplicate_session(name, r.to)).await)
            }),
        )
        .route("/api/v1/lights", put(|State(s): S, b: Option<Json<Value>>| async move { with_body!(b, |r| reply(s.upsert_light(r))) }))
        .route("/api/v1/lights/{id}", delete(|State(s): S, Path(id): Path<String>| async move { reply(s.remove_light(id)) }))
        .route(
            "/api/v1/cuts",
            get(|State(s): S| async move { reply(s.list_cuts()) })
                .put(|State(s): S, b: Option<Json<Value>>| async move { with_body!(b, |r| reply(s.upsert_cut(r))) }),
        )
        .route(
            "/api/v1/cuts/{id}",
            get(|State(s): S, Path(id): Path<String>| async move { reply(s.inspect_cut(&id)) })
                .patch(|State(s): S, Path(id): Path<String>, b: Option<Json<Value>>| async move { with_body!(b, |r| reply(s.patch_cut(id, r))) })
                .delete(|State(s): S, Path(id): Path<String>| async move { reply(s.remove_cut(id)) }),
        )
        .route("/api/v1/cuts/{id}/clone", post(|State(s): S, Path(id): Path<String>, b: Option<Json<Value>>| async move {
            with_body!(b, |r| reply(s.clone_cut(id, r)))
        }))
        .route("/api/v1/assets/bone-tags", put(|State(s): S, b: Option<Json<Value>>| async move { with_body!(b, |r| reply(s.upsert_bone_tag(r))) }))
        .route(
            "/api/v1/placements/{id}/clone",
            post(|State(s): S, Path(id): Path<String>, b: Option<Json<Value>>| async move {
                with_body!(b, |r: CloneTo| reply(s.clone_placement(crate::service::ClonePlacementReq { id, new_id: r.new_id })))
            }),
        )
        .route("/api/v1/render-pass", put(|State(s): S, b: Option<Json<Value>>| async move { with_body!(b, |r| reply(s.set_render_pass(r))) }))
        .route("/api/v1/undo", post(|State(s): S| async move { reply(s.undo()) }))
        .route("/api/v1/redo", post(|State(s): S| async move { reply(s.redo()) }))
        .route(
            "/api/v1/capture/contact-sheet",
            post(|State(s): S, b: Option<Json<Value>>| async move { with_body!(b, |r| blocking(s, move |s| s.export_contact_sheet(r)).await) }),
        )
        .route(
            "/api/v1/capture/pose-test-sheet",
            post(|State(s): S, b: Option<Json<Value>>| async move { with_body!(b, |r| blocking(s, move |s| s.pose_test_sheet(r)).await) }),
        )
        .route("/api/v1/camera", put(|State(s): S, b: Option<Json<Value>>| async move { with_body!(b, |r| reply(s.set_camera(r))) }))
        .route(
            "/api/v1/cuts/{id}/activate",
            post(|State(s): S, Path(id): Path<String>, b: Option<Json<Value>>| async move { with_body!(b, |r| reply(s.switch_cut(id, r))) }),
        )
        .route(
            "/api/v1/cuts/{id}/save-camera",
            post(|State(s): S, Path(id): Path<String>, b: Option<Json<Value>>| async move { with_body!(b, |r| reply(s.save_camera_to_cut(id, r))) }),
        )
        .route(
            "/api/v1/cuts/{id}/overrides/bulk",
            put(|State(s): S, Path(id): Path<String>, b: Option<Json<Value>>| async move {
                // Without a selection this is a single override for a placement named `bulk`, which the static segment shadows.
                // `null` is no selection, as the service reads it.
                let given = |v: &Value, k: &str| v.get(k).is_some_and(|x| !x.is_null());
                let single = b.as_ref().is_some_and(|Json(v)| !given(v, "placement_ids") && !given(v, "group_id"));
                if single { with_body!(b, |r| reply(s.set_cut_override(id, "bulk".into(), r))) } else { with_body!(b, |r| reply(s.apply_cut_overrides(id, r))) }
            }),
        )
        .route(
            "/api/v1/cuts/{id}/frame",
            post(|State(s): S, Path(id): Path<String>, b: Option<Json<Value>>| async move { with_body!(b, |r| blocking(s, move |s| s.frame_cut(id, r)).await) }),
        )
        .route(
            "/api/v1/placements/{id}/face",
            post(|State(s): S, Path(id): Path<String>, b: Option<Json<Value>>| async move { with_body!(b, |r| reply(s.face_placement(id, r))) }),
        )
        .route(
            "/api/v1/cuts/{id}/overrides/{placement}",
            put(|State(s): S, Path((id, placement)): Path<(String, String)>, b: Option<Json<Value>>| async move {
                with_body!(b, |r| reply(s.set_cut_override(id, placement, r)))
            }),
        )
        .route(
            "/api/v1/cuts/{id}/beats",
            get(|State(s): S, Path(id): Path<String>| async move { reply(s.list_beats(&id)) })
                .post(|State(s): S, Path(id): Path<String>, b: Option<Json<Value>>| async move { with_body!(b, |r| reply(s.upsert_beat(id, r))) }),
        )
        .route("/api/v1/cuts/{id}/beats/{beat}", delete(|State(s): S, Path((id, beat)): Path<(String, String)>| async move { reply(s.remove_beat(id, beat)) }))
        .route(
            "/api/v1/capture/photo",
            post(|State(s): S, b: Option<Json<Value>>| async move { with_body!(b, |r| blocking(s, move |s| s.capture_photo(r)).await) }),
        )
        .route(
            "/api/v1/capture/still",
            post(|State(s): S, b: Option<Json<Value>>| async move { with_body!(b, |r| blocking(s, move |s| s.capture_still(r)).await) }),
        )
        .route(
            "/api/v1/capture/frame-report",
            post(|State(s): S, b: Option<Json<Value>>| async move { with_body!(b, |r| blocking(s, move |s| s.frame_report(r)).await) }),
        )
        .route(
            "/api/v1/capture/sequence",
            post(|State(s): S, b: Option<Json<Value>>| async move { with_body!(b, |r| blocking(s, move |s| s.render_sequence(r)).await) }),
        )
        .route("/api/v1/system/resources", get(|State(s): S| async move { reply(s.get_resource_status()) }))
        .with_state(svc)
}
