use super::controllers::{
    create_link, delete_link, fetch_link, fetch_link_facets, list_links, list_my_links,
    preview_link, update_link, verify_link,
};
use crate::app::drivers::middlewares::rate_limit::{RateLimitConfig, UserRateLimitConfig};
use actix_governor::Governor;
use actix_web::{web, web::ServiceConfig};

/// `submit_ip` / `submit_user` are the limiters of `/organisation/create`:
/// both kinds of submission share one budget, as both fill the moderation queue.
/// `lookup_ip` / `lookup_user` cover the routes that only read a t.me page.
pub fn create_configure_services_closure(
    submit_ip: RateLimitConfig,
    submit_user: UserRateLimitConfig,
    lookup_ip: RateLimitConfig,
    lookup_user: UserRateLimitConfig,
) -> impl Fn(&mut ServiceConfig) {
    move |cfg: &mut ServiceConfig| {
        cfg.service(
            web::scope("/community-link")
                .route("/list", web::get().to(list_links))
                .route("/facets", web::get().to(fetch_link_facets))
                .route("/fetch/{id}", web::get().to(fetch_link))
                .route("/mine", web::get().to(list_my_links))
                .route(
                    "/create",
                    web::post()
                        .to(create_link)
                        .wrap(Governor::new(&submit_user))
                        .wrap(Governor::new(&submit_ip)),
                )
                .route(
                    "/preview",
                    web::post()
                        .to(preview_link)
                        .wrap(Governor::new(&lookup_user))
                        .wrap(Governor::new(&lookup_ip)),
                )
                .route(
                    "/update/{id}",
                    web::put()
                        .to(update_link)
                        .wrap(Governor::new(&lookup_user))
                        .wrap(Governor::new(&lookup_ip)),
                )
                .route("/delete/{id}", web::delete().to(delete_link))
                .route("/verify/{id}", web::put().to(verify_link)),
        );
    }
}
