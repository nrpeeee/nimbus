//! Both adapters must turn equivalent provider data into identical domain values.

mod common;

use nimbus_custom_provider::CustomProvider;
use nimbus_domain::{MediaId, MediaType, PlayableRef, StreamSource};
use nimbus_provider_api::{CatalogRequest, MediaProvider};
use nimbus_security::{NetworkPolicy, SafeHttpClient};
use nimbus_stremio::StremioProvider;

#[tokio::test]
async fn stremio_and_custom_adapters_agree() {
    let addr = common::mock().await;
    let http = SafeHttpClient::new(NetworkPolicy::from_strings(&[addr.to_string()]).0.shared());
    let st = StremioProvider::load(http.clone(), &format!("http://{addr}/stremio/manifest.json")).await.unwrap();
    let cu = CustomProvider::load(http.clone(), &format!("http://{addr}/custom")).await.unwrap();

    for media_type in [MediaType::Movie, MediaType::Series] {
        let req = CatalogRequest { catalog_id: "featured".into(), media_type, search: None, genre: None, skip: 0 };
        let mut a = st.get_catalog(&req).await.unwrap().items;
        let mut b = cu.get_catalog(&req).await.unwrap().items;
        a.iter_mut().chain(b.iter_mut()).for_each(|i| i.provider_id.clear());
        assert!(!a.is_empty());
        assert_eq!(a, b, "{media_type} catalog differs");
    }

    let id = MediaId::new("nmock", "101").unwrap();
    let mut a = st.get_metadata(MediaType::Series, &id).await.unwrap().unwrap();
    let mut b = cu.get_metadata(MediaType::Series, &id).await.unwrap().unwrap();
    a.provider_id.clear();
    b.provider_id.clear();
    assert_eq!(a, b, "details differ");

    let target = PlayableRef { media_type: MediaType::Series, id: id.clone(), video_id: Some("nmock:101:1:2".into()) };
    let urls = |v: Vec<nimbus_domain::StreamDescriptor>| -> Vec<String> {
        v.into_iter()
            .filter_map(|s| match s.source {
                StreamSource::Url { url } => Some(url),
                _ => None,
            })
            .collect()
    };
    assert_eq!(urls(st.get_streams(&target).await.unwrap()), urls(cu.get_streams(&target).await.unwrap()));

    // Unknown ids: None/empty, not errors.
    let missing = MediaId::new("nmock", "999").unwrap();
    assert!(st.get_metadata(MediaType::Movie, &missing).await.unwrap().is_none());
    assert!(cu.get_metadata(MediaType::Movie, &missing).await.unwrap().is_none());
    // Ids outside the declared prefixes aren't even requested.
    let other = MediaId::imdb("tt0111161").unwrap();
    assert!(st.get_metadata(MediaType::Movie, &other).await.unwrap().is_none());
}

#[tokio::test]
async fn search_and_genre_requests() {
    let addr = common::mock().await;
    let http = SafeHttpClient::new(NetworkPolicy::from_strings(&[addr.to_string()]).0.shared());
    let st = StremioProvider::load(http, &format!("http://{addr}/stremio/manifest.json")).await.unwrap();
    let r = |search: Option<&str>, genre: Option<&str>| CatalogRequest {
        catalog_id: "featured".into(),
        media_type: MediaType::Movie,
        search: search.map(Into::into),
        genre: genre.map(Into::into),
        skip: 0,
    };
    let s = st.get_catalog(&r(Some("night shift"), None)).await.unwrap();
    assert_eq!(s.items.len(), 1);
    assert_eq!(s.items[0].name, "Night Shift at Orbit 9");
    let g = st.get_catalog(&r(None, Some("Western"))).await.unwrap();
    assert_eq!(g.items.iter().map(|i| i.name.as_str()).collect::<Vec<_>>(), vec!["Copper Valley"]);
}
