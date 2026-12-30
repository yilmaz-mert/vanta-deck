//! The signed release of fitgirl-sync itself, in a folder of its own. Asks
//! GitHub and the site (about a hundred requests): run by hand, seldom.
//!
//! `cargo test real_tool -- --ignored --nocapture`

use std::time::Instant;

use super::*;
use crate::core::test_support::scratch;

#[tokio::test]
#[ignore = "asks GitHub and reads the whole site"]
async fn real_tool_from_the_download_to_the_magnet() -> AppResult<()> {
    let root = scratch("fitgirl-real")?;
    let db = Db::open(&root.join("vanta.db"))?;
    let tool = Arc::new(Tool::open(db.clone(), root.join("fitgirl"), Box::new(|step| println!("{step:?}")))?);
    let begun = Instant::now();
    let first = tool.run(Why::Page).await;
    println!("first: {first:?} in {:?}", begun.elapsed());
    assert!(matches!(first, Outcome::Updated(games) if games > 7_000));
    let begun = Instant::now();
    println!("second: {:?} in {:?}", tool.run(Why::User).await, begun.elapsed());
    // Looked up by hand: the game, not the extra torrent beside it.
    for (page, hash) in [("/blood-west/", "c2e62df4"), ("/far-cry-new-dawn/", "a85fe3b7"), ("/dragon-ball-z-kakarot/", "24e9b215")] {
        let magnet: String = db
            .run(move |c| Ok(c.query_row("SELECT magnet_uri FROM catalog_items WHERE direct_uris_json LIKE '%' || ?1 || '%'", [page], |r| r.get(0))?))
            .await?;
        assert!(magnet.contains(&format!("btih:{hash}")), "{page}: {magnet}");
    }
    let state = tool.state().await?;
    println!("{state:?}");
    assert!(state.ready && state.version.is_some());
    drop((tool, db));
    Ok(std::fs::remove_dir_all(root)?)
}
