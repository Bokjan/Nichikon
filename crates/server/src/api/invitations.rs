//! Links with which others get to see a home, or get an account, see [`invitations`].

use axum::{
    Json,
    extract::{Path, State},
    http::{HeaderMap, StatusCode, header},
};
use jiff::Timestamp;
use serde::{Deserialize, Serialize};
use tracing::{info, warn};
use utoipa::ToSchema;

use super::{
    access::{self, OwnerAccess, parse_number},
    account::{Account, SetCookie},
    error::{ApiError, ErrorBody, ErrorCode},
    session::{self, CurrentUser},
    sites::NOBODY,
};
use crate::{
    LinkToken, SiteId, accounts,
    invitations::{self, Found, Open, Scope},
    server::AppState,
    token::SessionToken,
};

#[derive(Serialize, ToSchema)]
pub struct Invitations {
    /// Those that can still be used. The oldest first.
    invitations: Vec<Invitation>,
}

/// An invitation that can still be used, without its link.
#[derive(Serialize, ToSchema)]
pub struct Invitation {
    id: i64,
    /// What the issuer has written down about it. The one who is invited never gets to see it.
    #[schema(required)]
    note: Option<String>,
    /// User name of the one who has issued it.
    issued_by: String,
    #[schema(value_type = String, format = DateTime)]
    created_at: Timestamp,
    #[schema(value_type = String, format = DateTime)]
    expires_at: Timestamp,
}

impl From<Open> for Invitation {
    fn from(open: Open) -> Self {
        Self {
            id: open.id,
            note: open.note,
            issued_by: open.issued_by,
            created_at: open.created_at,
            expires_at: open.expires_at,
        }
    }
}

/// An invitation to issue.
#[derive(Deserialize, ToSchema)]
pub struct NewInvitation {
    /// To remember for whom it is. One line. The one who is invited never gets to see it.
    #[schema(max_length = 50)]
    note: Option<String>,
}

/// A new invitation with its secret, which cannot be read again.
// Without `Debug`, because of the token.
#[derive(Serialize, ToSchema)]
pub struct IssuedInvitation {
    id: i64,
    /// Belongs behind the `#` in the address of the page `/invitation`.
    #[schema(format = Password)]
    token: String,
    #[schema(value_type = String, format = DateTime)]
    expires_at: Timestamp,
}

/// What follows the `#` in the link of an invitation.
// Without `Debug`, because of the token.
#[derive(Deserialize, ToSchema)]
pub struct InvitationLink {
    #[schema(format = Password)]
    token: String,
}

/// What an invitation is for.
#[derive(Serialize, ToSchema)]
pub struct InvitationDetails {
    /// Name of the home that can be seen with it. `null` if it is only for an account.
    #[schema(required)]
    site_name: Option<String>,
    /// User name of the one who invites.
    invited_by: String,
    #[schema(value_type = String, format = DateTime)]
    expires_at: Timestamp,
    /// Whether the user who is logged in has nothing to gain from it: they can see the home, or it is only
    /// for an account.
    already_member: bool,
}

/// An invitation, and who accepts it.
// Without `Debug`, because of the token and the password.
#[derive(Deserialize, ToSchema)]
pub struct Acceptance {
    #[schema(format = Password)]
    token: String,
    /// The name for a new account, or that of the user who is logged in. Not case sensitive.
    #[schema(max_length = 254)]
    username: String,
    /// For a new account. At least 3 of upper case, lower case, digits and symbols, and nothing but
    /// printable ASCII without spaces. `null` for the user who is logged in.
    // With this, leaving it out is an error and not the same as `null`.
    #[serde(deserialize_with = "Option::deserialize")]
    #[schema(required, format = Password, min_length = 8, max_length = 1024)]
    new_password: Option<String>,
}

/// What somebody has got from an invitation.
#[derive(Serialize, ToSchema)]
pub struct Accepted {
    account: Account,
    /// Number of the home that they can see now. `null` if the invitation was only for an account.
    #[schema(required)]
    site_id: Option<i64>,
}

/// The invitations to see a home
///
/// Only for its owner.
#[utoipa::path(
    get,
    path = "/sites/{id}/invitations",
    params(("id" = i64, Path, description = "Number of the site")),
    responses(
        (status = 200, description = "Those that can still be used, possibly none", body = Invitations),
        (status = 401, description = "`unauthenticated`", body = ErrorBody),
        (status = 403, description = "`not_owner`", body = ErrorBody),
        (status = 404, description = "`not_found`, also if the user may not see the site", body = ErrorBody),
        (status = 500, description = "`internal`", body = ErrorBody),
        (status = 503, description = "`unavailable`", body = ErrorBody),
    )
)]
pub async fn list_site_invitations(
    State(app): State<AppState>,
    OwnerAccess(access): OwnerAccess,
) -> Result<Json<Invitations>, ApiError> {
    list(&app, Scope::Site(access.site)).await
}

/// Invite somebody to see a home
///
/// Only for its owner. The answer is the only place where the token of the link can be read. It works once
/// and for seven days. A home can be shared with 20 people, and open invitations count. In 30 days, a user
/// who is no administrator can bring in 20 new users, together with everybody whom these have invited. Open
/// invitations count here as well.
#[utoipa::path(
    post,
    path = "/sites/{id}/invitations",
    params(("id" = i64, Path, description = "Number of the site")),
    request_body = NewInvitation,
    responses(
        (status = 201, description = "Issued", body = IssuedInvitation),
        (status = 400, description = "`invalid_name`, if the note is not fit, or `invalid_request`", body = ErrorBody),
        (status = 401, description = "`unauthenticated`", body = ErrorBody),
        (status = 403, description = "`not_owner` or `forbidden_origin`", body = ErrorBody),
        (status = 404, description = "`not_found`, also if the user may not see the site", body = ErrorBody),
        (status = 409, description = "`too_many_invitations` or `too_many_new_users`", body = ErrorBody),
        (status = 413, description = "`request_too_large`", body = ErrorBody),
        (status = 415, description = "`unsupported_media_type`", body = ErrorBody),
        (status = 500, description = "`internal`", body = ErrorBody),
        (status = 503, description = "`unavailable`", body = ErrorBody),
    )
)]
pub async fn invite_to_site(
    State(app): State<AppState>,
    OwnerAccess(access): OwnerAccess,
    Json(new): Json<NewInvitation>,
) -> Result<(StatusCode, Json<IssuedInvitation>), ApiError> {
    issue(&app, Scope::Site(access.site), access.user, new).await
}

/// Withdraw an invitation to see a home
///
/// Only for its owner.
#[utoipa::path(
    delete,
    path = "/sites/{id}/invitations/{invitation_id}",
    params(
        ("id" = i64, Path, description = "Number of the site"),
        ("invitation_id" = i64, Path, description = "Number of the invitation"),
    ),
    responses(
        (status = 204, description = "Withdrawn"),
        (status = 401, description = "`unauthenticated`", body = ErrorBody),
        (status = 403, description = "`not_owner` or `forbidden_origin`", body = ErrorBody),
        (status = 404, description = "`not_found`, also if it has been used, or the user may not see the site", body = ErrorBody),
        (status = 500, description = "`internal`", body = ErrorBody),
        (status = 503, description = "`unavailable`", body = ErrorBody),
    )
)]
pub async fn withdraw_site_invitation(
    State(app): State<AppState>,
    OwnerAccess(access): OwnerAccess,
    Path((_, invitation)): Path<(String, String)>,
) -> Result<StatusCode, ApiError> {
    withdraw(&app, Scope::Site(access.site), &invitation).await
}

/// Find out what an invitation is for
///
/// Works without a login, and does not use it up.
#[utoipa::path(
    post,
    path = "/invitations/lookup",
    request_body = InvitationLink,
    responses(
        (status = 200, description = "The invitation is valid", body = InvitationDetails),
        (status = 400, description = "`invalid_request`", body = ErrorBody),
        (status = 403, description = "`forbidden_origin`", body = ErrorBody),
        (status = 404, description = "`invalid_link`, whatever the reason", body = ErrorBody),
        (status = 413, description = "`request_too_large`", body = ErrorBody),
        (status = 415, description = "`unsupported_media_type`", body = ErrorBody),
        (status = 500, description = "`internal`", body = ErrorBody),
        (status = 503, description = "`unavailable`", body = ErrorBody),
    ),
    security((), ("session" = []))
)]
pub async fn lookup_invitation(
    State(app): State<AppState>,
    user: Option<CurrentUser>,
    Json(link): Json<InvitationLink>,
) -> Result<Json<InvitationDetails>, ApiError> {
    let (_, found) = find(&app, &link.token).await?;
    let already_member = match (user, found.scope) {
        (None, _) => false,
        (Some(_), Scope::Server) => true,
        (Some(user), Scope::Site(site)) => {
            accounts::role(&app.pool, user.id, site).await?.is_some()
        }
    };
    Ok(Json(InvitationDetails {
        site_name: found.site_name,
        invited_by: found.issued_by,
        expires_at: found.expires_at,
        already_member,
    }))
}

/// Accept an invitation
///
/// Either with a new account, for which this browser is then logged in, in place of a session that it had
/// before. Or, for a home, as the user who is logged in. It is used up only if this succeeds.
#[utoipa::path(
    post,
    path = "/invitations/accept",
    request_body = Acceptance,
    responses(
        (status = 200, description = "Accepted", body = Accepted, headers(
            ("Set-Cookie" = String, description = "The session of a new account")
        )),
        (status = 400, description = "`invalid_username`, `password_too_short`, `password_too_long`, `password_too_simple`, `password_invalid_characters` or `invalid_request`", body = ErrorBody),
        (status = 401, description = "`unauthenticated`, if there is no new password", body = ErrorBody),
        (status = 403, description = "`forbidden_origin`", body = ErrorBody),
        (status = 404, description = "`invalid_link`, whatever the reason", body = ErrorBody),
        (status = 409, description = "`username_taken`, `already_member` or `other_user`", body = ErrorBody),
        (status = 413, description = "`request_too_large`", body = ErrorBody),
        (status = 415, description = "`unsupported_media_type`", body = ErrorBody),
        (status = 500, description = "`internal`", body = ErrorBody),
        (status = 503, description = "`unavailable`", body = ErrorBody),
    ),
    security((), ("session" = []))
)]
pub async fn accept_invitation(
    State(app): State<AppState>,
    headers: HeaderMap,
    user: Option<CurrentUser>,
    Json(acceptance): Json<Acceptance>,
) -> Result<(Option<SetCookie>, Json<Accepted>), ApiError> {
    let Acceptance {
        token,
        username,
        new_password,
    } = acceptance;
    if let Some(password) = new_password {
        let username = accounts::check_new_user(&username, &password)?;
        // Before the hash, so that only those with a valid link can have one calculated. Nobody can
        // guess 256 bits, so the attempts are not counted.
        let (token, _) = find(&app, &token).await?;
        if accounts::is_taken(&app.pool, &username).await? {
            return Err(ErrorCode::UsernameTaken.into());
        }
        let Some(turn) = app.passwords.turn().await else {
            warn!("invitation not accepted: too many at the same time");
            return Err(ErrorCode::Unavailable.into());
        };
        let hash = turn.hash(password).await?;
        let replaced = app.cookies.read(&headers);
        let (session, accepted) = join_as_new(&app, token, username, hash, replaced).await?;
        let cookie = [(header::SET_COOKIE, app.cookies.set(&session))];
        return Ok((Some(cookie), Json(accepted)));
    }
    let user = user.ok_or(ErrorCode::Unauthenticated)?;
    // Another tab may have changed who is logged in, and the page still shows the one from before.
    if username.to_lowercase() != user.account.username {
        return Err(ErrorCode::OtherUser.into());
    }
    let (token, _) = find(&app, &token).await?;
    Ok((None, Json(join(&app, token, user).await?)))
}

/// Creates an account and logs the browser in. All of it or nothing.
async fn join_as_new(
    app: &AppState,
    token: LinkToken,
    username: String,
    password_hash: String,
    replaced: Option<SessionToken>,
) -> Result<(SessionToken, Accepted), ApiError> {
    let (pool, now) = (app.pool.clone(), app.clock.now());
    access::change(app, async move {
        let mut tx = pool.begin().await?;
        // Without a commit, it is rolled back, and the invitation stays.
        let invitation = invitations::take(&mut tx, &token, now).await?;
        let Found { scope, issuer, .. } = invitation.ok_or(ErrorCode::InvalidLink)?;
        let (hash, inviter) = (&password_hash, Some(issuer));
        let user = accounts::insert_user(&mut *tx, &username, hash, false, inviter, now).await?;
        let site_id = match scope {
            Scope::Server => None,
            Scope::Site(site) => {
                invitations::add_viewer(&mut *tx, site, user, now).await?;
                Some(site.0)
            }
        };
        let (session, logged_out) = session::start(&mut tx, user, now, replaced).await?;
        tx.commit().await?;
        info!(
            user = user.0,
            by = issuer.0,
            site = site_id,
            "account created with an invitation"
        );
        let account = Account {
            username,
            is_admin: false,
            password_set_at: now,
            password_set_with_link: false,
        };
        Ok(((session, Accepted { account, site_id }), logged_out))
    })
    .await
}

/// Lets a user who has an account see one more home.
async fn join(app: &AppState, token: LinkToken, user: CurrentUser) -> Result<Accepted, ApiError> {
    let (pool, now) = (app.pool.clone(), app.clock.now());
    access::change(app, async move {
        let mut tx = pool.begin().await?;
        // Without a commit, it is rolled back, and the invitation stays.
        let invitation = invitations::take(&mut tx, &token, now).await?;
        let Scope::Site(site) = invitation.ok_or(ErrorCode::InvalidLink)?.scope else {
            return Err(ErrorCode::AlreadyMember.into());
        };
        // Another tab may just have logged out.
        if !session::is_valid(&mut *tx, &user.session, now).await? {
            return Err(ErrorCode::Unauthenticated.into());
        }
        if !invitations::add_viewer(&mut *tx, site, user.id, now).await? {
            return Err(ErrorCode::AlreadyMember.into());
        }
        tx.commit().await?;
        info!(user = user.id.0, site = site.0, "invitation accepted");
        let accepted = Accepted {
            account: user.account,
            site_id: Some(site.0),
        };
        Ok((accepted, NOBODY))
    })
    .await
}

async fn find(app: &AppState, token: &str) -> Result<(LinkToken, Found), ApiError> {
    let token = LinkToken::parse(token).ok_or(ErrorCode::InvalidLink)?;
    let found = invitations::find(&app.pool, &token, app.clock.now()).await?;
    Ok((token, found.ok_or(ErrorCode::InvalidLink)?))
}

/// The access has to be checked before this and the next two.
pub async fn list(app: &AppState, scope: Scope) -> Result<Json<Invitations>, ApiError> {
    let open = invitations::list(&app.pool, scope, app.clock.now()).await?;
    let invitations = open.into_iter().map(Invitation::from).collect();
    Ok(Json(Invitations { invitations }))
}

pub async fn issue(
    app: &AppState,
    scope: Scope,
    issuer: CurrentUser,
    new: NewInvitation,
) -> Result<(StatusCode, Json<IssuedInvitation>), ApiError> {
    let (pool, now) = (app.pool.clone(), app.clock.now());
    let issued = access::change(app, async move {
        let mut tx = pool.begin().await?;
        let issued = invitations::issue(&mut tx, scope, issuer.id, new.note.as_deref(), now);
        let issued = issued.await?;
        // A new password may just have ended the session and withdrawn all invitations. This one would be
        // left over. Without a commit, it is rolled back.
        if !session::is_valid(&mut *tx, &issuer.session, now).await? {
            return Err(ErrorCode::Unauthenticated.into());
        }
        tx.commit().await?;
        info!(
            user = issuer.id.0,
            site = number_of(scope),
            invitation = issued.id,
            "invitation issued"
        );
        let issued = IssuedInvitation {
            id: issued.id,
            token: issued.token.expose().to_owned(),
            expires_at: issued.expires_at,
        };
        Ok((issued, NOBODY))
    });
    Ok((StatusCode::CREATED, Json(issued.await?)))
}

pub async fn withdraw(app: &AppState, scope: Scope, id: &str) -> Result<StatusCode, ApiError> {
    let id = parse_number(id).ok_or(ErrorCode::NotFound)?;
    let pool = app.pool.clone();
    access::change(app, async move {
        if !invitations::withdraw(&pool, scope, id).await? {
            return Err(ErrorCode::NotFound.into());
        }
        info!(
            site = number_of(scope),
            invitation = id,
            "invitation withdrawn"
        );
        Ok(((), NOBODY))
    })
    .await?;
    Ok(StatusCode::NO_CONTENT)
}

/// For the log.
fn number_of(scope: Scope) -> Option<i64> {
    match scope {
        Scope::Server => None,
        Scope::Site(SiteId(site)) => Some(site),
    }
}
