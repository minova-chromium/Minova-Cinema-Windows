use super::*;

const PREVIEW: &str = "/library/parts/31/indexes/sd/12345";
const ART: &str = "/library/metadata/11/thumb/1700000000";
const PERSON: &str = "https://metadata-static.plex.tv/people/a/portrait.jpg";

#[test]
fn metadata_preserves_full_genre_list_dates_and_provider_ids() {
    let item = parse(&serde_json::json!({
        "type":"movie", "ratingKey":8, "tagline":"  On the road. ",
        "originallyAvailableAt":"2024-02-29", "guid":"plex://movie/test",
        "Guid":[{"id":"imdb://tt10001"},{"id":"tmdb://92"},{"id":""}],
        "Genre":[{"tag":"Drama"},{"tag":"Crime"},{"tag":"History"},{"tag":"Adventure"},{"tag":"Crime"}]
    }));
    assert_eq!(item.key, "8");
    assert_eq!(item.tagline, "On the road.");
    assert_eq!(item.year, 2024);
    assert_eq!(item.release_date, 20240229);
    assert_eq!(item.alternate_guids, ["imdb://tt10001", "tmdb://92"]);
    assert_eq!(item.genre, "Drama, Crime, History, Adventure");
    for bad in ["2023-02-29", "2024-06-31", "2024-13-01", ""] {
        let t = parse(&serde_json::json!({"year":"2023", "originallyAvailableAt":bad}));
        assert_eq!(t.release_date, 20230000);
    }
}

#[test]
fn season_and_episode_keys_use_the_same_plex_hierarchy() {
    let season = parse(&serde_json::json!({
        "type":"season","ratingKey":"10","parentRatingKey":7,"index":2,
        "thumb":ART, "viewedLeafCount":12,"leafCount":12
    }));
    let episode = parse(&serde_json::json!({
        "type":"episode","ratingKey":"14","parentRatingKey":"10","grandparentRatingKey":"7",
        "parentIndex":2,"index":1
    }));
    assert_eq!(
        (season.season, season.poster.as_str(), season.watched),
        (2, ART, true)
    );
    assert_eq!(season.season_key, episode.season_key);
    assert_eq!(episode.season_key, "10");
    assert_eq!(season.show_key, episode.show_key);
    assert_eq!(episode.show_key, "7");
}

fn png(width: u32) -> Vec<u8> {
    let mut bytes = std::io::Cursor::new(Vec::new());
    image::RgbaImage::from_pixel(width, 1, image::Rgba([9, 20, 33, 255]))
        .write_to(&mut bytes, image::ImageFormat::Png)
        .unwrap();
    bytes.into_inner()
}

// Each test uses its own loopback port and synthetic credentials. Verify the
// actual outbound requests as well as the decoded images.
fn mock(responses: Vec<Vec<u8>>) -> (Server, std::thread::JoinHandle<Vec<Url>>) {
    let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
    listener.set_nonblocking(true).unwrap();
    let server = Server {
        name: "Test".into(),
        base: format!("http://{}", listener.local_addr().unwrap()),
        id: "test-client".into(),
        token: "test-token".into(),
    };
    let worker = std::thread::spawn(move || {
        let mut requests = Vec::new();
        for bytes in responses {
            let deadline = Instant::now() + Duration::from_secs(5);
            let mut socket = loop {
                match listener.accept() {
                    Ok((socket, _)) => break socket,
                    Err(e)
                        if e.kind() == std::io::ErrorKind::WouldBlock
                            && Instant::now() < deadline =>
                    {
                        std::thread::sleep(Duration::from_millis(2));
                    }
                    Err(e) => panic!("Missing mock Plex request: {e}"),
                }
            };
            socket.set_nonblocking(false).unwrap();
            socket
                .set_read_timeout(Some(Duration::from_secs(3)))
                .unwrap();
            socket
                .set_write_timeout(Some(Duration::from_secs(3)))
                .unwrap();
            let mut request = Vec::new();
            let mut buffer = [0; 1024];
            while !request.ends_with(b"\r\n\r\n") {
                let n = socket.read(&mut buffer).unwrap();
                assert!(n > 0 && request.len() < 16384);
                request.extend_from_slice(&buffer[..n]);
            }
            let request = String::from_utf8(request).unwrap();
            assert!(request.starts_with("GET /"));
            let target = request.split_whitespace().nth(1).unwrap();
            assert!(!target.contains("test-token"));
            let headers = request.to_ascii_lowercase();
            assert!(headers.contains("\r\nx-plex-token: test-token\r\n"));
            assert!(headers.contains("\r\nx-plex-client-identifier: test-client\r\n"));
            requests.push(Url::parse(&format!("http://localhost{target}")).unwrap());
            let headers = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: image/png\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                bytes.len()
            );
            std::io::Write::write_all(&mut socket, headers.as_bytes()).unwrap();
            std::io::Write::write_all(&mut socket, &bytes).unwrap();
        }
        requests
    });
    (server, worker)
}

#[test]
fn episode_lookup_is_one_server_only_search_with_encoded_user_input() {
    let body = serde_json::json!({"MediaContainer":{"Hub":[
        {"Metadata":[{"type":"movie","ratingKey":"45","title":"Film"}]},
        {"Metadata":[
            {"type":"episode","ratingKey":"49","title":"Once"},
            {"type":"episode","ratingKey":"49","title":"Once"},
            {"type":"episode","ratingKey":"plex://episode/cloud","title":"External"}
        ]}
    ]}});
    let (server, worker) = mock(vec![body.to_string().into_bytes()]);
    assert!(server.search_episodes("a").unwrap().is_empty());
    let results = server.search_episodes(" A&B + S2? ").unwrap();
    assert_eq!(results.len(), 1);
    assert_eq!(results[0].name, "Once");
    let requests = worker.join().unwrap();
    assert_eq!(requests[0].path(), "/hubs/search");
    let params: std::collections::HashMap<_, _> = requests[0].query_pairs().collect();
    assert_eq!(params["query"], "A&B + S2?");
    assert_eq!(params["includeExternalMedia"], "0");
    assert_eq!(params["limit"], "32");
}

#[test]
fn library_paging_preserves_provider_id_parameters() {
    let (server, worker) = mock(vec![br#"{"MediaContainer":{"size":0}}"#.to_vec()]);
    server
        .list("/library/sections/2/all?includeGuids=1")
        .unwrap();
    let requests = worker.join().unwrap();
    let params: std::collections::HashMap<_, _> = requests[0].query_pairs().collect();
    assert_eq!(params["includeGuids"], "1");
    assert_eq!(params["X-Plex-Container-Start"], "0");
}

#[test]
fn artwork_uses_server_transcoder_for_library_and_plex_portraits() {
    let (server, worker) = mock(vec![png(1), png(1)]);
    for path in [ART, PERSON] {
        let image = server.art(path, 360).unwrap();
        assert_eq!(image.get_pixel(0, 0).0, [9, 20, 33, 255]);
    }
    for (request, source) in worker.join().unwrap().iter().zip([ART, PERSON]) {
        assert_eq!(request.path(), "/photo/:/transcode");
        let params: std::collections::HashMap<_, _> = request.query_pairs().collect();
        assert_eq!(params["url"], source);
        assert_eq!(params["width"], "360");
        assert_eq!(params["height"], "720");
    }
}

#[test]
fn bad_transcode_falls_back_to_original_library_art() {
    let (server, worker) = mock(vec![b"bad image".to_vec(), png(1)]);
    assert!(server.art(ART, 180).is_some());
    let requests = worker.join().unwrap();
    assert_eq!(requests[0].path(), "/photo/:/transcode");
    assert_eq!(requests[1].path(), ART);
}

#[test]
fn preview_requests_exact_timestamp_and_rejects_bad_or_oversized_images() {
    let mut oversized = png(1);
    oversized.resize(512 * 1024 + 1, 0);
    let (server, worker) = mock(vec![png(2), b"bad image".to_vec(), png(2049), oversized]);
    assert_eq!(server.preview(PREVIEW).unwrap().dimensions(), (2, 1));
    for _ in 0..3 {
        assert!(server.preview(PREVIEW).is_none());
    }
    for request in worker.join().unwrap() {
        assert_eq!(request.path(), PREVIEW);
        assert!(request.query().is_none());
    }
}

#[test]
fn invalid_paths_never_reach_the_server() {
    // The single response must remain available for the final valid request.
    let (server, worker) = mock(vec![png(1)]);
    for path in [
        "",
        "//other.invalid/library/art",
        "/library/../private",
        "/library/https://other.invalid/image",
        "https://other.invalid/people/a",
        "https://metadata-static.plex.tv/people/a?query",
        "https://metadata-static.plex.tv/people/a#fragment",
        "https://metadata-static.plex.tv/people/../other",
    ] {
        assert!(server.art(path, 120).is_none(), "{path}");
    }
    for path in [
        ART,
        "/library/parts/x/indexes/sd/1",
        "/library/parts/1/indexes/sd/-5",
        "/library/parts/1/indexes/sd/42?query",
        "/library/parts/1/indexes/hd/42",
        "/library/parts/1/indexes/sd/42/extra",
        "https://other.invalid/library/parts/1/indexes/sd/42",
    ] {
        assert!(server.preview(path).is_none(), "{path}");
    }
    assert!(server.preview(PREVIEW).is_some());
    assert_eq!(worker.join().unwrap()[0].path(), PREVIEW);
}
