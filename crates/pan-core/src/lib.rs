//! Core data types for the Pan Usenet newsreader.
//!
//! Ported from the GNOME Pan C++ sources under `src/pan/` (GPL-2.0-or-later).
//! This crate has no platform-specific code, so it builds on Linux and Windows.

pub mod article;
pub mod article_number;
pub mod binary;
pub mod cache;
pub mod config;
pub mod connection;
pub mod connection_limit;
pub mod headers;
pub mod import;
pub mod logging;
pub mod message_id;
pub mod mime;
pub mod newsgroup;
pub mod nntp;
pub mod nntp_test_config;
pub mod numbers;
pub mod nzb;
pub mod par2;
pub mod pgp;
pub mod scoring;
pub mod xref;

pub use article::{Article, ArticleError};
pub use article_number::{ArticleCount, ArticleNumber, InvalidArticleNumber};
pub use binary::{
    assemble_yenc_parts, decode_uuencode, decode_yenc_part, BinaryError, UuFile, YencPart,
};
pub use cache::{Cache, CacheError, CacheWriter, GroupRecord, HeaderRecord, JobRecord, JobState};
pub use config::{
    AppPaths, Config, ConfigError, InvalidLogLevel, InvalidTlsMode, LogLevel, Preferences,
    ServerConfig, TlsMode,
};
pub use connection::{ManagedConnection, ServerConnectionGate};
pub use connection_limit::{ConnectionLimit, InvalidConnectionLimit};
pub use headers::{Header, HeaderError, Headers};
pub use import::{import_pan_profile, ImportError, ImportedProfile, ImportedReadState};
pub use logging::{
    capture_failed_body, cleanup_old_logs, init_logging, install_panic_hook, read_recent_lines,
    redact_nntp_line, CapturedFailure, LogGuard, LoggingError, LOG_FILE_PREFIX, LOG_KEEP_DAYS,
    MAX_FAILED_BODY_BYTES,
};
pub use message_id::{MessageId, MessageIdError};
pub use mime::{
    boundary_from_content_type, decode_base64, decode_charset, decode_quoted_printable,
    decode_text, decode_transfer, parse_multipart, MimeError, MimePart,
};
pub use newsgroup::{NewsgroupName, NewsgroupNameError};
pub use nntp::{GroupStatus, NntpClient, NntpError, NntpReply};
pub use nntp_test_config::{
    load_test_server, parse_test_server_csv, TestConfigError, TestServerConfig,
};
pub use numbers::{Numbers, NumbersError, Range};
pub use nzb::{
    ExportError, ExportTarget, Nzb, NzbError, NzbExport, NzbFile, NzbSegment, StubNzbExport,
};
pub use par2::{
    auto_check, auto_check_with_cancel, create_par2, find_par2_index, repair_par2,
    repair_par2_with_cancel, verify_par2, verify_par2_with_cancel, Par2Error, Par2Report,
    Par2State,
};
pub use pgp::{
    decrypt_body, encrypt_body, generate_key as generate_pgp_key, sign_body, verify_signed_body,
    MemorySecretStore, OsKeyringStore, PgpError, PgpKeyStore, SecretStore,
};
pub use scoring::{
    build_score_string_at, filter_articles, thread_score_entry, thread_score_items, AddItem,
    ArticleInfo, Filter, FilterInfo, MatchKind, Rule, RuleKind, RuleOutcome, RuleSet, ScoreError,
    ScoreItem, ScoreSection, Scorefile, TextMatch, IGNORE_SCORE, WATCH_SCORE,
};
pub use xref::{Target, Xref};
