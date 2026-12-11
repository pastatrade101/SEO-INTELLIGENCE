//! Operator CLI: migrations, first-admin bootstrap and key generation.

use std::io::BufRead;

use anyhow::{bail, Context};
use base64::engine::general_purpose::STANDARD;
use base64::Engine;
use clap::{Parser, Subcommand};
use rand::RngCore;
use seo_config::{DatabaseConfig, Env};
use seo_core::{validate, Secret};

#[derive(Parser)]
#[command(name = "seo-cli", about = "SEO Intelligence Platform operations")]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Apply pending migrations. SEO_DATABASE_URL must connect as the schema owner role.
    Migrate,
    /// Create the first platform administrator and an organization they own.
    /// The password is read from SEO_BOOTSTRAP_PASSWORD or, if unset, from stdin.
    Bootstrap {
        #[arg(long)]
        email: String,
        #[arg(long)]
        name: String,
        #[arg(long)]
        org_name: String,
        #[arg(long)]
        org_slug: String,
    },
    /// Print a new random 256-bit master key (base64) for SEO_MASTER_KEY.
    GenerateMasterKey,
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    match Cli::parse().command {
        Command::GenerateMasterKey => {
            let mut key = [0u8; 32];
            rand::rngs::OsRng.fill_bytes(&mut key);
            println!("{}", STANDARD.encode(key));
        }
        Command::Migrate => {
            let pool = seo_db::connect(&DatabaseConfig::load(&Env)?).await?;
            seo_db::migrate(&pool).await.context("migration failed")?;
            println!(
                "migrations applied ({} known)",
                seo_db::MIGRATOR.migrations.len()
            );
        }
        Command::Bootstrap {
            email,
            name,
            org_name,
            org_slug,
        } => {
            let email = validate::email("email", &email)?.to_lowercase();
            let name = validate::name("name", &name, 200)?;
            let org_name = validate::name("org_name", &org_name, 200)?;
            let org_slug = validate::slug("org_slug", &org_slug)?;
            let password = match std::env::var("SEO_BOOTSTRAP_PASSWORD") {
                Ok(p) if !p.is_empty() => p,
                _ => {
                    eprintln!("password (min 12 chars), then Enter:");
                    let mut line = String::new();
                    std::io::stdin().lock().read_line(&mut line)?;
                    line.trim_end_matches(['\r', '\n']).to_string()
                }
            };
            if let Err(m) = seo_security::password_policy(&password) {
                bail!(m);
            }
            let hash = seo_security::hash_password(&Secret::new(password))?;
            let pool = seo_db::connect(&DatabaseConfig::load(&Env)?).await?;
            let mut tx = pool.begin().await?;
            let admins: i64 =
                seo_db::sqlx::query_scalar("SELECT count(*) FROM users WHERE is_platform_admin")
                    .fetch_one(&mut *tx)
                    .await?;
            if admins > 0 {
                bail!("a platform administrator already exists; use the API to add users");
            }
            let user = seo_db::users::create_user(&mut tx, &email, &name, &hash, true).await?;
            let org = seo_db::orgs::create_organization(&mut tx, &org_name, &org_slug).await?;
            seo_db::orgs::upsert_membership(&mut tx, org.id, user.id, "owner").await?;
            let mut ttx = seo_db::TenantTx::from_tx(tx, org.id).await?;
            seo_db::audit::record(
                ttx.conn(),
                &seo_db::audit::AuditEntry {
                    organization_id: Some(org.id),
                    actor: seo_db::audit::Actor::System,
                    action: "system.bootstrap",
                    target_type: Some("user"),
                    target_id: Some(user.id),
                    metadata: serde_json::json!({ "organization_slug": org.slug }),
                    request_id: None,
                },
            )
            .await?;
            ttx.commit().await?;
            println!(
                "created platform admin {} and organization {} ({})",
                user.email, org.slug, org.id
            );
        }
    }
    Ok(())
}
