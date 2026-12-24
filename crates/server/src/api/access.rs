//! Who may see a site.

use anyhow::Context as _;
use axum::{
    extract::{FromRequestParts, RawPathParams},
    http::request::Parts,
};

use super::{
    error::{ApiError, ErrorCode},
    session::{self, CurrentUser},
};
use crate::{
    SiteId, UserId,
    accounts::{self, Role, Site},
    server::AppState,
};

/// A user and the site `{id}` in the path, which that user may see. As an argument of a handler, it
/// refuses requests without a valid session, and answers `not_found` if the user has no role in the
/// site.
///
/// That answer is the same whether the site belongs to others, does not exist, or cannot exist
/// because its number is none. Nobody can find out which sites there are.
pub struct SiteAccess {
    pub user: CurrentUser,
    pub site: SiteId,
    pub role: Role,
}

impl FromRequestParts<AppState> for SiteAccess {
    type Rejection = ApiError;

    async fn from_request_parts(parts: &mut Parts, app: &AppState) -> Result<Self, ApiError> {
        let user = <CurrentUser as FromRequestParts<_>>::from_request_parts(parts, app).await?;
        let path = path_of(parts, app).await?;
        let id = path.iter().find(|(name, _)| *name == "id");
        let site = SiteId(parse_number(id)?);
        let role = accounts::role(&app.pool, user.id, site).await?;
        Ok(Self {
            user,
            site,
            role: role.ok_or(ErrorCode::NotFound)?,
        })
    }
}

/// The last number in the path: of something in a home or on the server. What is none gives the same
/// `not_found` as a number of nothing. After [`OwnerAccess`] or [`AdminAccess`] in the arguments of a
/// handler, so that others learn nothing from it.
///
/// Whether it belongs to the home is not known here, so the change has to ask for both.
pub struct LastNumber(pub i64);

impl FromRequestParts<AppState> for LastNumber {
    type Rejection = ApiError;

    async fn from_request_parts(parts: &mut Parts, app: &AppState) -> Result<Self, ApiError> {
        let path = path_of(parts, app).await?;
        Ok(Self(parse_number(path.iter().last())?))
    }
}

async fn path_of(parts: &mut Parts, app: &AppState) -> Result<RawPathParams, ApiError> {
    let path = RawPathParams::from_request_parts(parts, app).await;
    // Of what is not even text.
    path.map_err(|_| ErrorCode::NotFound.into())
}

/// Accepts a number only as the server itself writes it, so that everything has a single address.
fn parse_number(part: Option<(&str, &str)>) -> Result<i64, ErrorCode> {
    let (_, text) = part.ok_or(ErrorCode::NotFound)?;
    let number: i64 = text.parse().map_err(|_| ErrorCode::NotFound)?;
    if number.to_string() == text {
        Ok(number)
    } else {
        Err(ErrorCode::NotFound)
    }
}

/// Like [`SiteAccess`], but only for owners of the site. For everything that changes a site or shows more
/// than its readings.
///
/// Viewers get `not_owner`. They know that the site exists, so there is nothing to hide.
pub struct OwnerAccess(pub SiteAccess);

impl FromRequestParts<AppState> for OwnerAccess {
    type Rejection = ApiError;

    async fn from_request_parts(parts: &mut Parts, app: &AppState) -> Result<Self, ApiError> {
        let access = SiteAccess::from_request_parts(parts, app).await?;
        match access.role {
            Role::Owner => Ok(Self(access)),
            Role::Viewer => Err(ErrorCode::NotOwner.into()),
        }
    }
}

/// The user who sent a request, who has to be an administrator. For the users of this server, and never for
/// anything in a home: nobody gets to see one here.
///
/// Others get `not_admin`. That there are administrators is no secret.
pub struct AdminAccess(pub CurrentUser);

impl FromRequestParts<AppState> for AdminAccess {
    type Rejection = ApiError;

    async fn from_request_parts(parts: &mut Parts, app: &AppState) -> Result<Self, ApiError> {
        let user = <CurrentUser as FromRequestParts<_>>::from_request_parts(parts, app).await?;
        if user.account.is_admin {
            Ok(Self(user))
        } else {
            Err(ErrorCode::NotAdmin.into())
        }
    }
}

/// Makes a change that takes access away from users, and then ends what they are watching and may
/// not see any more. Everything that ends a session or a role goes through here. Other changes do as well,
/// with nobody whom they concern.
///
/// `change` returns whom it concerns, once it is committed. It runs to its end even if the request is
/// given up meanwhile, because the browser has closed the connection or it takes too long. Otherwise
/// the change could be made without anybody hearing of it. The server waits for it when it stops.
pub async fn change<T: Send + 'static>(
    app: &AppState,
    change: impl Future<Output = Result<(T, impl IntoIterator<Item = UserId>), ApiError>>
    + Send
    + 'static,
) -> Result<T, ApiError> {
    let hub = app.hub.clone();
    let task = app.tasks.spawn(async move {
        let (value, users) = change.await?;
        for user in users {
            hub.access_changed(user);
        }
        Ok(value)
    });
    task.await.context("a change of access has failed")?
}

impl SiteAccess {
    /// Checks again whether the session is valid and the user may see the site.
    pub async fn check(&self, app: &AppState) -> Result<(), ApiError> {
        if !session::is_valid(&app.pool, &self.user.session, app.clock.now()).await? {
            return Err(ErrorCode::Unauthenticated.into());
        }
        let role = accounts::role(&app.pool, self.user.id, self.site).await?;
        role.map(|_| ()).ok_or(ErrorCode::NotFound.into())
    }

    /// The site itself.
    pub async fn details(&self, app: &AppState) -> Result<Site, ApiError> {
        let site = accounts::site(&app.pool, self.site, self.role).await?;
        site.ok_or(ErrorCode::NotFound.into())
    }
}
