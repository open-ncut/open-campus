use anyhow::Result;
use xym_reader::{SyncConfig, XymClient};

fn main() -> Result<()> {
    let mut config = SyncConfig::default();
    if let Some(arg) = std::env::args().nth(1) {
        config.school_id = arg.parse()?;
    }
    let client = XymClient::new(config)?;

    let schools = client.fetch_schools()?;
    println!("schools: {}", schools.len());
    for school in schools {
        println!("  {} {}", school.id, school.name);
    }

    let topics = client.fetch_topics()?;
    println!("topics: {}", topics.len());
    for topic in topics.iter().take(3) {
        println!("  {} {}", topic.id, topic.name);
    }

    let plates = client.fetch_plates()?;
    println!("plates: {}", plates.len());
    for plate in plates.iter().take(3) {
        println!("  {} {}", plate.id, plate.name);
    }

    let hot = client.fetch_hot_posts()?;
    println!("hot posts: {}", hot.len());
    for post in hot.iter().take(3) {
        println!(
            "  {} {}",
            post.id,
            post.content.lines().next().unwrap_or("")
        );
    }

    let search = client.fetch_search_hot()?;
    println!("hot words: {}", search.words.len());
    for word in search.words.iter().take(3) {
        println!("  {} {}", word.hot, word.word);
    }
    Ok(())
}
