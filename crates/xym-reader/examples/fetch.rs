use std::num::NonZeroUsize;

use anyhow::{Context, Result, bail};
use xym_reader::{SyncConfig, XymClient};

fn main() -> Result<()> {
    let mut config = SyncConfig::default();
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--school-id" => {
                config.school_id = args
                    .next()
                    .context("missing value for --school-id")?
                    .parse()?;
            }
            "--pages" => {
                config.pages = args
                    .next()
                    .context("missing value for --pages")?
                    .parse::<NonZeroUsize>()?;
            }
            "--page-size" => {
                config.page_size = args
                    .next()
                    .context("missing value for --page-size")?
                    .parse::<NonZeroUsize>()?;
            }
            "--with-comments" => config.with_comments = true,
            other => bail!("unknown argument: {other}"),
        }
    }

    let client = XymClient::new(config)?;
    let page = client.fetch_timeline(None, None)?;
    for post in &page.posts {
        let first_line = post
            .content
            .lines()
            .map(str::trim)
            .find(|line| !line.is_empty())
            .unwrap_or("(无正文)");
        println!(
            "#{} [{}] {} (赞 {}, 评论 {}) {}",
            post.id, post.created_at, post.author, post.like_count, post.comment_count, first_line
        );
    }
    println!("共 {} 条，next_page={:?}", page.posts.len(), page.next_page);
    for warning in page.warnings {
        eprintln!("warning: {warning}");
    }
    Ok(())
}
