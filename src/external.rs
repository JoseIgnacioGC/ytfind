use crate::models::{Diagnostic, RydStats, SponsorSegment};
use reqwest::Client;
use serde::Deserialize;
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::Semaphore;

#[derive(Deserialize)]
struct RydRaw {
    likes: Option<u64>,
    #[serde(rename = "archivedLikes")]
    archived_likes: Option<u64>,
    #[serde(rename = "rawLikes")]
    raw_likes: Option<u64>,
    dislikes: Option<u64>,
    #[serde(rename = "archivedDislikes")]
    archived_dislikes: Option<u64>,
    #[serde(rename = "viewCount")]
    view_count: Option<u64>,
    rating: Option<f64>,
}

#[derive(Deserialize)]
struct SbRaw {
    segment: Vec<f64>,
    category: String,
}

pub fn build_http_client() -> Client {
    Client::builder()
        .timeout(Duration::from_millis(2600))
        .connect_timeout(Duration::from_millis(1500))
        .user_agent(format!("ytfind/{}", env!("CARGO_PKG_VERSION")))
        .build()
        .unwrap_or_else(|_| Client::new())
}

pub async fn fetch_ryd_batch(
    client: &Client,
    ids: &[String],
    max_concurrency: usize,
) -> (HashMap<String, RydStats>, Option<Diagnostic>) {
    if ids.is_empty() {
        return (HashMap::new(), None);
    }
    let sem = Arc::new(Semaphore::new(max_concurrency.max(1)));
    let mut handles = Vec::with_capacity(ids.len());

    for id in ids {
        let id_owned = id.clone();
        let client_cloned = client.clone();
        let sem_cloned = Arc::clone(&sem);
        handles.push(tokio::spawn(async move {
            let _permit = sem_cloned.acquire_owned().await.ok();
            let url = format!("https://returnyoutubedislikeapi.com/votes?videoId={id_owned}");
            match client_cloned.get(&url).send().await {
                Ok(resp) if resp.status().is_success() => match resp.json::<RydRaw>().await {
                    Ok(raw) => {
                        let resolved_likes = match raw.likes {
                            Some(l) if l > 0 => Some(l),
                            _ => raw
                                .archived_likes
                                .filter(|&v| v > 0)
                                .or_else(|| raw.raw_likes.filter(|&v| v > 0))
                                .or(raw.likes),
                        };
                        let resolved_dislikes = match raw.dislikes {
                            Some(d) if d > 0 => Some(d),
                            _ => raw.archived_dislikes.filter(|&v| v > 0).or(raw.dislikes),
                        };
                        Ok((
                            id_owned,
                            RydStats {
                                likes: resolved_likes,
                                dislikes: resolved_dislikes,
                                view_count: raw.view_count,
                                rating: raw.rating,
                            },
                        ))
                    }
                    Err(e) => Err(e.to_string()),
                },
                Ok(resp) => Err(format!("HTTP {}", resp.status().as_u16())),
                Err(e) => Err(e.to_string()),
            }
        }));
    }

    let mut out = HashMap::new();
    let mut first_err: Option<String> = None;
    for h in handles {
        if let Ok(res) = h.await {
            match res {
                Ok((id, stats)) => {
                    out.insert(id, stats);
                }
                Err(e) => {
                    if first_err.is_none() {
                        first_err = Some(e);
                    }
                }
            }
        }
    }

    let diag = if out.is_empty() {
        first_err.map(|e| Diagnostic::ryd_unavailable(&e))
    } else {
        None
    };
    (out, diag)
}

pub async fn fetch_sponsorblock_batch(
    client: &Client,
    ids: &[String],
    max_concurrency: usize,
) -> (HashMap<String, Vec<SponsorSegment>>, Option<Diagnostic>) {
    if ids.is_empty() {
        return (HashMap::new(), None);
    }
    let sem = Arc::new(Semaphore::new(max_concurrency.max(1)));
    let mut handles = Vec::with_capacity(ids.len());

    for id in ids {
        let id_owned = id.clone();
        let client_cloned = client.clone();
        let sem_cloned = Arc::clone(&sem);
        handles.push(tokio::spawn(async move {
            let _permit = sem_cloned.acquire_owned().await.ok();
            let url = format!(
                "https://sponsor.ajay.app/api/skipSegments?videoID={id_owned}&categories=%5B%22sponsor%22,%22selfpromo%22,%22interaction%22%5D"
            );
            match client_cloned.get(&url).send().await {
                Ok(resp) if resp.status().as_u16() == 404 => Ok((id_owned, Vec::new())),
                Ok(resp) if resp.status().is_success() => match resp.json::<Vec<SbRaw>>().await {
                    Ok(raws) => {
                        let segs = raws
                            .into_iter()
                            .filter_map(|r| {
                                if r.segment.len() >= 2 {
                                    Some(SponsorSegment {
                                        start: r.segment[0],
                                        end: r.segment[1],
                                        category: r.category,
                                    })
                                } else {
                                    None
                                }
                            })
                            .collect();
                        Ok((id_owned, segs))
                    }
                    Err(e) => Err(e.to_string()),
                },
                Ok(resp) => Err(format!("HTTP {}", resp.status().as_u16())),
                Err(e) => Err(e.to_string()),
            }
        }));
    }

    let mut out = HashMap::new();
    let mut err_count = 0usize;
    let mut first_err: Option<String> = None;
    for h in handles {
        if let Ok(res) = h.await {
            match res {
                Ok((id, segs)) => {
                    out.insert(id, segs);
                }
                Err(e) => {
                    err_count += 1;
                    if first_err.is_none() {
                        first_err = Some(e);
                    }
                }
            }
        }
    }

    let diag = if err_count == ids.len() {
        first_err.map(|e| Diagnostic::sponsorblock_unavailable(&e))
    } else {
        None
    };
    (out, diag)
}

pub async fn probe_external_health(client: &Client) -> (bool, bool) {
    let ryd_fut = async {
        client
            .get("https://returnyoutubedislikeapi.com/votes?videoId=dQw4w9WgXcQ")
            .send()
            .await
            .map(|r| r.status().is_success())
            .unwrap_or(false)
    };
    let sb_fut = async {
        client
            .get("https://sponsor.ajay.app/api/skipSegments?videoID=dQw4w9WgXcQ")
            .send()
            .await
            .map(|r| r.status().is_success() || r.status().as_u16() == 404)
            .unwrap_or(false)
    };
    tokio::join!(ryd_fut, sb_fut)
}
