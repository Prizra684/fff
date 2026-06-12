#![allow(unused_variables)]
#![allow(dead_code)]

extern crate hex;
use aes_gcm::{Aes256Gcm, Key, Nonce};
use aes_gcm::aead::{Aead, KeyInit};
use rand::RngCore;
use std::time::Duration;
use std::sync::Mutex;
use tauri::Manager;
use zeroize::Zeroize;
use pqcrypto_kyber::kyber1024::{keypair, PublicKey, SecretKey};
use futures_util::{SinkExt, StreamExt};
use tokio_tungstenite::connect_async;
use tokio_tungstenite::tungstenite::protocol::Message as WsMessage;
use serde_json::json;
use rusqlite::Connection;
use uuid::Uuid;
use ed25519_dalek::SigningKey;

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct UserProfile {
    pub user_id: String,
    pub public_key_hex: String,
    pub display_name: String,
    pub username: String,
    pub bio: String,
}

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PeerContact {
    pub user_id: String,
    pub display_name: String,
}

#[derive(Zeroize)]
#[zeroize(drop)]
pub struct ZeroizedKey {
    pub bytes: [u8; 32],
}

pub struct AppState {
    db_conn: Mutex<Option<Connection>>,
    profile: Mutex<Option<UserProfile>>,
    symmetric_key: Mutex<Option<ZeroizedKey>>,
}

struct QuantumSession {
    _public_key: PublicKey,
    _secret_key: SecretKey,
}

fn init_database_and_profile(app_handle: &tauri::AppHandle) -> Result<(Connection, UserProfile), String> {
    let mut db_path = app_handle.path().app_data_dir().map_err(|e| e.to_string())?;
    std::fs::create_dir_all(&db_path).map_err(|e| e.to_string())?;
    db_path.push("history.db");
    
    // 1. Сначала ОДИН РАЗ открываем базу данных
    let conn = Connection::open(db_path).map_err(|e| e.to_string())?;

    // 2. Создаем таблицу чатов (группы, каналы, диалоги)
    conn.execute("CREATE TABLE IF NOT EXISTS chats (
        chat_id TEXT PRIMARY KEY,
        chat_type TEXT NOT NULL,
        title TEXT NOT NULL,
        avatar_letter TEXT NOT NULL,
        created_at DATETIME DEFAULT CURRENT_TIMESTAMP
    )", []).map_err(|e| e.to_string())?;

    // 3. Создаем таблицу сообщений с привязкой к chat_id
    conn.execute("CREATE TABLE IF NOT EXISTS messages (
        id INTEGER PRIMARY KEY AUTOINCREMENT, 
        chat_id TEXT NOT NULL,
        sender TEXT NOT NULL, 
        encrypted_text BLOB NOT NULL, 
        timestamp DATETIME DEFAULT CURRENT_TIMESTAMP
    )", []).map_err(|e| e.to_string())?;

    // 4. Автоматически добавляем тестовые группу и канал
    let _ = conn.execute("INSERT OR IGNORE INTO chats (chat_id, chat_type, title, avatar_letter) VALUES 
        ('global_group', 'group', '🔒 Post-Quantum Group', 'G'),
        ('news_channel', 'channel', '📢 Crypto News Channel', 'C')", []);

    // 5. Пересоздаем таблицы профиля и контактов, как делали раньше
    let _ = conn.execute("DROP TABLE IF EXISTS profile;", []);
    conn.execute("CREATE TABLE IF NOT EXISTS profile (user_id TEXT PRIMARY KEY, public_key_hex TEXT NOT NULL, display_name TEXT NOT NULL DEFAULT 'Anon User', username TEXT NOT NULL DEFAULT '', bio TEXT NOT NULL DEFAULT '')", []).map_err(|e| e.to_string())?;
    conn.execute("CREATE TABLE IF NOT EXISTS contacts (user_id TEXT PRIMARY KEY, display_name TEXT NOT NULL)", []).map_err(|e| e.to_string())?;

    let existing_profile = {
        let mut stmt = conn.prepare("SELECT user_id, public_key_hex, display_name, username, bio FROM profile LIMIT 1").map_err(|e| e.to_string())?;
        stmt.query_row([], |row| {
            Ok(UserProfile {
                user_id: row.get(0)?,
                public_key_hex: row.get(1)?,
                display_name: row.get(2)?,
                username: row.get(3)?,
                bio: row.get(4)?,
            })
        })
    };

    let profile = match existing_profile {
        Ok(prof) => prof,
        Err(_) => {
            let mut secret_bytes = [0u8; 32];
            rand::thread_rng().fill_bytes(&mut secret_bytes);
            let signing_key = SigningKey::from_bytes(&secret_bytes);
            let anonymous_id = Uuid::new_v4().to_string();
            let public_key_hex = hex::encode(signing_key.verifying_key().to_bytes());
            let new_profile = UserProfile { user_id: anonymous_id, public_key_hex, display_name: "Anon User".to_string(), username: "".to_string(), bio: "".to_string() };
            let _ = conn.execute("INSERT INTO profile (user_id, public_key_hex, display_name, username, bio) VALUES (?1, ?2, ?3, ?4, ?5)", rusqlite::params![new_profile.user_id, new_profile.public_key_hex, new_profile.display_name, new_profile.username, new_profile.bio]);
            new_profile
        }
    };

    Ok((conn, profile))
}


fn generate_post_quantum_keypair() -> QuantumSession {
    let (pk, sk) = keypair();
    QuantumSession { _public_key: pk, _secret_key: sk }
}

async fn connect_to_signaling_node(my_id: String) {
    let url = "ws://127.0.0.1:8080";
    if let Ok((ws_stream, _)) = connect_async(url).await {
        let (mut write, _) = ws_stream.split();
        let _ = write.send(WsMessage::Text(json!({"type": "register", "userId": my_id}).to_string())).await;
    }
}

fn encrypt_packet_with_key(payload: &mut Vec<u8>, key_bytes: &[u8; 32]) -> Result<Vec<u8>, String> {
    let block_size = 256;
    let padding_len = if payload.is_empty() {
        block_size
    } else {
        block_size - (payload.len() % block_size)
    };
    
    payload.resize(payload.len() + padding_len, padding_len as u8);
    let cipher = Aes256Gcm::new(Key::<Aes256Gcm>::from_slice(key_bytes));
    
    let mut nonce_bytes = [0u8; 12];
    rand::thread_rng().fill_bytes(&mut nonce_bytes);
    
    let encrypted = cipher
        .encrypt(Nonce::from_slice(&nonce_bytes), payload.as_slice())
        .map_err(|e| format!("Encryption failed: {:?}", e))?;
    
    let mut result = nonce_bytes.to_vec();
    result.extend_from_slice(&encrypted);
    payload.zeroize();
    Ok(result)
}

fn encrypt_packet(state: &AppState, payload: &mut Vec<u8>) -> Result<Vec<u8>, String> {
    let guard = state.symmetric_key.lock().unwrap();
    if let Some(key) = &*guard {
        encrypt_packet_with_key(payload, &key.bytes)
    } else {
        Err("symmetric key not initialized".to_string())
    }
}

fn start_high_precision_traffic(state: std::sync::Arc<AppState>) {
    tauri::async_runtime::spawn(async move {
        let mut timer = tokio::time::interval(Duration::from_millis(400));
        loop {
            timer.tick().await;
            let mut dummy = Vec::new();
            let _ = encrypt_packet(&state, &mut dummy);
        }
    });
}

// --- КОМАНДЫ ДЛЯ ФРОНТЕНДА ---

#[tauri::command]
fn get_my_identity(state: tauri::State<'_, AppState>) -> Result<UserProfile, String> {
    let guard = state.profile.lock().unwrap();
    guard.clone().ok_or_else(|| "Профиль не найден".to_string())
}

#[tauri::command]
fn get_secure_username() -> String { 
    "Anon_Crypto_User".to_string() 
}

#[tauri::command]
fn send_secure_message(state: tauri::State<'_, AppState>, mut payload: Vec<u8>, recipient: String) -> Result<(), String> {
    let encrypted = encrypt_packet(&state, &mut payload)?;
    let guard = state.db_conn.lock().unwrap();
    if let Some(conn) = &*guard {
        let _ = conn.execute("INSERT INTO messages (sender, encrypted_text) VALUES (?1, ?2)", rusqlite::params![recipient, encrypted]);
    }
    payload.zeroize();
    Ok(())
}

#[tauri::command]
fn save_user_profile() -> Result<(), String> {
    Ok(())
}

#[tauri::command]
fn clear_chat_history(state: tauri::State<'_, AppState>) -> Result<(), String> {
    let guard = state.db_conn.lock().unwrap();
    if let Some(conn) = &*guard {
        let _ = conn.execute("DELETE FROM messages", []);
    }
    Ok(())
}

#[tauri::command]
fn add_peer_contact(state: tauri::State<'_, AppState>, user_id: String, display_name: String) -> Result<(), String> {
    let guard = state.db_conn.lock().unwrap();
    if let Some(conn) = &*guard {
        conn.execute(
            "INSERT OR IGNORE INTO contacts (user_id, display_name) VALUES (?1, ?2)",
            rusqlite::params![user_id, display_name],
        ).map_err(|e| e.to_string())?;
        println!("[📡 P2P Поиск] Новый контакт добавлен: {}", user_id);
    }
    Ok(())
}

#[tauri::command]
fn get_saved_contacts(state: tauri::State<'_, AppState>) -> Result<Vec<PeerContact>, String> {
    let guard = state.db_conn.lock().unwrap();
    let mut contacts = Vec::new();
    if let Some(conn) = &*guard {
        let mut stmt = conn.prepare("SELECT user_id, display_name FROM contacts").map_err(|e| e.to_string())?;
        let mut rows = stmt.query([]).map_err(|e| e.to_string())?;
        while let Some(row) = rows.next().map_err(|e| e.to_string())? {
            let u_id: String = row.get(0).map_err(|e| e.to_string())?;
            let d_name: String = row.get(1).map_err(|e| e.to_string())?;
            contacts.push(PeerContact {
                user_id: u_id,
                display_name: d_name,
            });
        }
    }
    Ok(contacts)
}

// --- КОМАНДА ДЛЯ ГЕНЕРАЦИИ QR-КОДА ---
#[tauri::command]
fn get_my_qr_string(state: tauri::State<'_, AppState>) -> Result<String, String> {
    let guard = state.profile.lock().unwrap();
    if let Some(p) = &*guard {
        // 1. Сериализуем профиль в JSON строку
        let json_profile = serde_json::to_string(p).map_err(|e| e.to_string())?;
        
        // 2. Генерируем QR-код на стороне бэкенда на Rust
        if let Ok(code) = qrcode::QrCode::new(json_profile.as_bytes()) {
            let image = code.render::<qrcode::render::unicode::Dense1x2>()
                .dark_color(qrcode::render::unicode::Dense1x2::Light)
                .light_color(qrcode::render::unicode::Dense1x2::Dark)
                .build();
            
            // 3. Печатаем QR-код прямо в консоль терминала VS Code для проверки!
            println!("\n--- ВАШ ПОСТКВАНТОВЫЙ QR-КОД (ID) ---");
            println!("{}", image);
            println!("=====================================\n");
        }

        Ok(json_profile)
    } else {
        Err("Профиль отсутствует".to_string())
    }
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_shell::init())
        .setup(|app| {
            let app_handle = app.handle();
            
            // Инициализация БД и профиля пользователя
            let (conn, profile) = match init_database_and_profile(app_handle) {
                Ok(res) => res,
                Err(e) => {
                    eprintln!("Ошибка инициализации базы данных: {}", e);
                    return Err(e.into());
                }
            };

            let user_id = profile.user_id.clone();
            
            // КРИТИЧЕСКИЙ ВЫВОД QR-КОДА В ТЕРМИНАЛ ПРИ СТАРТЕ
            if let Ok(code) = qrcode::QrCode::new(profile.public_key_hex.as_bytes()) {
                let image = code.render::<qrcode::render::unicode::Dense1x2>()
                    .dark_color(qrcode::render::unicode::Dense1x2::Light)
                    .light_color(qrcode::render::unicode::Dense1x2::Dark)
                    .build();
                println!("\n=======================================================");
                println!("[🔐 POST-QUANTUM PASSPORT] Ваш публичный крипто-ID:");
                println!("ID Пользователя: {}", user_id);
                println!("Публичный Ключ:  {}", profile.public_key_hex);
                println!("\nОТСКАНЕРУЙТЕ ДЛЯ ДОБАВЛЕНИЯ В КОНТАКТЫ:\n");
                println!("{}", image);
                println!("=======================================================\n");
            }

            // Создаем глобальное состояние приложения
            let state_arc = std::sync::Arc::new(AppState {
                db_conn: Mutex::new(Some(conn)),
                profile: Mutex::new(Some(profile)),
                symmetric_key: Mutex::new(None), 
            });

            app.manage(state_arc.clone());

            // Подключение к сигнальному серверу в фоновом потоке
            tauri::async_runtime::spawn(async move {
                connect_to_signaling_node(user_id).await;
            });

            // Запуск генерации фонового криптографического трафика для маскировки
            start_high_precision_traffic(state_arc);

            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            get_my_identity,
            get_secure_username,
            send_secure_message,
            save_user_profile,
            clear_chat_history,
            add_peer_contact,
            get_saved_contacts,
            get_my_qr_string
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
