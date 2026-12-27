//! The weather at a home, and the postal code that says where it is.

use axum::{Json, extract::State, http::StatusCode};
use serde::{Deserialize, Serialize};
use tracing::info;
use utoipa::ToSchema;

use super::{
    access::{self, OwnerAccess, SiteAccess},
    attempts::Name,
    error::{ApiError, ErrorBody, ErrorCode},
    sites::NOBODY,
};
use crate::{
    SiteId, accounts,
    server::AppState,
    weather::{Cell, Intensity, PostalCode, Precipitation, Sky},
};

/// Where a home is. Does not implement `Debug`, because only the owner may know.
#[derive(Serialize, ToSchema)]
pub struct SitePostalCode {
    /// 7 digits without the hyphen. `null` if there is none.
    #[schema(required, pattern = "^[0-9]{7}$", example = "1000001")]
    postal_code: Option<String>,
}

/// Where a home is from now on.
#[derive(Deserialize, ToSchema)]
pub struct NewPostalCode {
    /// 7 digits, in half width and without the hyphen.
    #[schema(
        min_length = 7,
        max_length = 7,
        pattern = "^[0-9]{7}$",
        example = "1000001"
    )]
    postal_code: String,
}

/// The postal code of a home
///
/// Only the owner can see it. It is only for the weather, and for where the sun and the moon are.
#[utoipa::path(
    get,
    path = "/sites/{id}/postal-code",
    params(("id" = i64, Path, description = "Number of the site")),
    responses(
        (status = 200, description = "The postal code, if there is one", body = SitePostalCode),
        (status = 401, description = "`unauthenticated`", body = ErrorBody),
        (status = 403, description = "`not_owner`", body = ErrorBody),
        (status = 404, description = "`not_found`, also if the user may not see the site", body = ErrorBody),
        (status = 500, description = "`internal`", body = ErrorBody),
        (status = 503, description = "`unavailable`", body = ErrorBody),
    )
)]
pub async fn get_postal_code(
    State(app): State<AppState>,
    OwnerAccess(access): OwnerAccess,
) -> Result<Json<SitePostalCode>, ApiError> {
    let code = accounts::postal_code(&app.pool, access.site).await?;
    Ok(Json(SitePostalCode {
        postal_code: code.map(PostalCode::expose),
    }))
}

/// Say where a home is
///
/// The weather is that of this place from then on. Nobody but the owner gets to see the postal code, and it
/// never leaves the server: the weather service only gets the middle of a square of about 5 km.
///
/// A user can do this 10 times in 24 hours, for all homes together. A code that the server does not know counts too, but
/// not what is no code at all.
#[utoipa::path(
    put,
    path = "/sites/{id}/postal-code",
    params(("id" = i64, Path, description = "Number of the site")),
    request_body = NewPostalCode,
    responses(
        (status = 204, description = "Stored"),
        (status = 400, description = "`invalid_postal_code` if it is not 7 digits, `unknown_postal_code` if the server does not know where that is, or `invalid_request`", body = ErrorBody),
        (status = 401, description = "`unauthenticated`", body = ErrorBody),
        (status = 403, description = "`not_owner` or `forbidden_origin`", body = ErrorBody),
        (status = 404, description = "`not_found`, also if the user may not see the site", body = ErrorBody),
        (status = 413, description = "`request_too_large`", body = ErrorBody),
        (status = 415, description = "`unsupported_media_type`", body = ErrorBody),
        (status = 429, description = "`too_many_postal_codes`. `Retry-After` says how many seconds to wait", body = ErrorBody),
        (status = 500, description = "`internal`", body = ErrorBody),
        (status = 503, description = "`unavailable`", body = ErrorBody),
    )
)]
pub async fn put_postal_code(
    State(app): State<AppState>,
    OwnerAccess(access): OwnerAccess,
    Json(new): Json<NewPostalCode>,
) -> Result<StatusCode, ApiError> {
    let code = PostalCode::parse(&new.postal_code).ok_or(ErrorCode::InvalidPostalCode)?;
    let counted = app.postal_codes.begin(Name::of(access.user.id));
    counted.map_err(|too_many| ApiError::later(ErrorCode::TooManyPostalCodes, too_many))?;
    code.cell().ok_or(ErrorCode::UnknownPostalCode)?;
    change(&app, access.site, Some(code)).await
}

/// Forget where a home is
///
/// Also if that is not known.
#[utoipa::path(
    delete,
    path = "/sites/{id}/postal-code",
    params(("id" = i64, Path, description = "Number of the site")),
    responses(
        (status = 204, description = "Removed"),
        (status = 401, description = "`unauthenticated`", body = ErrorBody),
        (status = 403, description = "`not_owner` or `forbidden_origin`", body = ErrorBody),
        (status = 404, description = "`not_found`, also if the user may not see the site", body = ErrorBody),
        (status = 500, description = "`internal`", body = ErrorBody),
        (status = 503, description = "`unavailable`", body = ErrorBody),
    )
)]
pub async fn delete_postal_code(
    State(app): State<AppState>,
    OwnerAccess(access): OwnerAccess,
) -> Result<StatusCode, ApiError> {
    change(&app, access.site, None).await
}

async fn change(
    app: &AppState,
    site: SiteId,
    code: Option<PostalCode>,
) -> Result<StatusCode, ApiError> {
    let pool = app.pool.clone();
    let changed = access::change(app, async move {
        accounts::set_postal_code(&pool, site, code).await?;
        // Never which one.
        let is_there = code.is_some();
        info!(site = site.0, is_there, "postal code changed");
        Ok(((), NOBODY))
    });
    changed.await?;
    Ok(StatusCode::NO_CONTENT)
}

/// The present weather at a home. What is not known is `null`, and then nothing should be shown of it: it does not
/// mean that the sky is clear.
#[derive(Serialize, ToSchema)]
pub struct Weather {
    /// `null` if nothing is known.
    #[schema(required)]
    source: Option<WeatherSource>,
    /// How much of the sky is covered by clouds.
    #[schema(required, maximum = 100)]
    cloud_cover_percent: Option<u8>,
    #[schema(required)]
    precipitation: Option<Precipitation>,
    /// `null` also if nothing falls.
    #[schema(required)]
    intensity: Option<Intensity>,
    /// Where the sun and the moon are seen from. `null` if the home has no postal code.
    #[schema(required)]
    position: Option<Position>,
}

/// Where the weather is from. `forecast`: Open-Meteo, for the place of the home. Whoever shows this has to show a link
/// to https://open-meteo.com/ beside it. `generation`: guessed from what the solar panels generate, so nothing is
/// known about rain and snow.
#[derive(Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum WeatherSource {
    Forecast,
    Generation,
}

/// Rounded to whole degrees, which is about 100 km. That is enough for the sun and the moon, and everybody with whom
/// the home is shared can see it.
#[derive(Serialize, ToSchema)]
pub struct Position {
    /// Degrees to the north.
    latitude: i32,
    /// Degrees to the east.
    longitude: i32,
}

impl From<Cell> for Position {
    fn from(cell: Cell) -> Self {
        let (latitude, longitude) = cell.whole_degrees();
        Self {
            latitude,
            longitude,
        }
    }
}

/// The weather
///
/// At this moment. If the home has a postal code, a weather service is asked for it, but only if nobody has done so
/// within the last 15 minutes. If the service does not answer, its last answer counts for an hour. This can take up to
/// 3 seconds; an answer that takes longer is there the next time.
///
/// In all other cases, it is guessed how cloudy it is, by comparing what the solar panels generate with what they did at
/// this time on the days before. There is no guess if something else can be the reason for little power: at night and
/// with a low sun, with restraint, a fault, without the grid, with a full battery from which nothing is sold, or without
/// enough readings.
#[utoipa::path(
    get,
    path = "/sites/{id}/weather",
    params(("id" = i64, Path, description = "Number of the site")),
    responses(
        (status = 200, description = "What is known of the weather, possibly nothing", body = Weather),
        (status = 401, description = "`unauthenticated`", body = ErrorBody),
        (status = 404, description = "`not_found`, also if the user may not see the site", body = ErrorBody),
        (status = 500, description = "`internal`", body = ErrorBody),
        (status = 503, description = "`unavailable`", body = ErrorBody),
    )
)]
pub async fn get_weather(
    State(app): State<AppState>,
    access: SiteAccess,
) -> Result<Json<Weather>, ApiError> {
    let code = accounts::postal_code(&app.pool, access.site).await?;
    let cell = code.and_then(PostalCode::cell);
    let forecast = match cell {
        Some(cell) => app.forecasts.at(cell).await,
        None => None,
    };
    let (source, sky) = match forecast {
        Some(sky) => (Some(WeatherSource::Forecast), sky),
        None => {
            let guess = app.guesses.at(&app.pool, access.site, app.clock.now());
            let guess = guess.await?;
            let source = guess.map(|_| WeatherSource::Generation);
            (source, guess.unwrap_or_default())
        }
    };
    let Sky {
        cloud_cover,
        precipitation,
        intensity,
    } = sky;
    Ok(Json(Weather {
        source,
        cloud_cover_percent: cloud_cover,
        precipitation,
        intensity,
        position: cell.map(Into::into),
    }))
}
