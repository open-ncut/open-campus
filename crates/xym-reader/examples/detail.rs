use anyhow::{Context, Result, bail};
use xym_reader::{SyncConfig, XymClient};

fn main() -> Result<()> {
    let mut config = SyncConfig::default();
    let mut args = std::env::args().skip(1);
    let mut post_id = None;
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--post-id" => {
                post_id = Some(
                    args.next()
                        .context("missing value for --post-id")?
                        .parse::<u64>()?,
                );
            }
            "--school-id" => {
                config.school_id = args
                    .next()
                    .context("missing value for --school-id")?
                    .parse()?;
            }
            other => bail!("unknown argument: {other}"),
        }
    }
    let post_id = post_id.context("missing --post-id")?;

    let client = XymClient::new(config)?;
    let post = client.fetch_post_detail(post_id)?;
    println!(
        "#{} [{}] {} (赞 {}, 评论 {})",
        post.id, post.created_at, post.author, post.like_count, post.comment_count
    );
    println!("{}", post.content);
    for comment in &post.comments {
        let parent = comment.parent_id.as_deref().unwrap_or("-");
        println!(
            "- {} [parent={}] {}",
            comment.author, parent, comment.content
        );
    }
    Ok(())
}
