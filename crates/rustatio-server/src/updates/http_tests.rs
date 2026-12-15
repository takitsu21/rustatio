use super::*;

#[test]
fn failed_update_checks_retry_before_the_regular_interval() {
    assert_eq!(refresh_delay(true), RETRY_INTERVAL);
    assert_eq!(refresh_delay(false), CHECK_INTERVAL);
    assert!(refresh_delay(true) < refresh_delay(false));
    assert!(!refresh_delay(true).is_zero());
}

#[tokio::test]
async fn installation_requires_same_origin_and_a_matching_verified_release() -> anyhow::Result<()> {
    let (restart, _receiver) = mpsc::channel(1);
    let mut service = Service {
        current: "2.9.0",
        deployment: Deployment::Docker,
        cache: Arc::new(Mutex::new(Cache {
            update: Some(Update { version: "2.10.0".into(), digest: Some("a".repeat(64)) }),
            phase: Phase::Idle,
            writable: false,
        })),
        restart,
    };
    let request = || Json(Install { version: "2.10.0".into() });
    let post = |service: &Service, headers| install(State(service.clone()), headers, request());
    assert_eq!(post(&service, HeaderMap::new()).await.status(), StatusCode::FORBIDDEN);
    service.deployment = Deployment::Standalone;
    assert_eq!(post(&service, HeaderMap::new()).await.status(), StatusCode::FORBIDDEN);
    service.cache.lock().await.writable = true;
    service.current = "0.1.0";
    assert_eq!(post(&service, HeaderMap::new()).await.status(), StatusCode::FORBIDDEN);
    service.current = "2.9.0";
    let mut headers = HeaderMap::new();
    headers.insert("origin", "https://other.example".parse()?);
    headers.insert("host", "server.example".parse()?);
    assert_eq!(post(&service, headers).await.status(), StatusCode::FORBIDDEN);
    for (version, digest, phase) in [
        ("2.11.0", Some("a".repeat(64)), Phase::Idle),
        ("2.10.0", None, Phase::Idle),
        ("2.10.0", Some("a".repeat(64)), Phase::Downloading),
    ] {
        *service.cache.lock().await = Cache {
            update: Some(Update { version: version.into(), digest }),
            phase,
            writable: true,
        };
        assert_eq!(post(&service, HeaderMap::new()).await.status(), StatusCode::CONFLICT);
    }
    Ok(())
}
