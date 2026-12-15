use std::time::Duration;
use tokio::task::JoinHandle;

/// Dropping a timed-out `JoinHandle` detaches the worker. Always join before
/// allowing shutdown to take a final snapshot.
pub async fn finish(mut handle: JoinHandle<()>, grace: Duration) {
    match tokio::time::timeout(grace, &mut handle).await {
        Ok(Ok(())) => {}
        Ok(Err(error)) => log::error!("Worker failed: {error}"),
        Err(_) => {
            log::warn!("Worker did not stop within {grace:?}, aborting");
            handle.abort();
            if let Err(error) = handle.await {
                if !error.is_cancelled() {
                    log::error!("Worker failed during shutdown: {error}");
                }
            }
        }
    }
}
