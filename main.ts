// --- ОПИСАНИЕ ИНТЕРФЕЙСОВ ДАННЫХ ---
interface UserProfile {
  user_id: string;
  public_key_hex: string;
  display_name: string;
  username: string;
  bio: string;
}

// Глобальная переменная, куда мы сохраним объект invoke из Tauri
// @ts-ignore
const { invoke } = window.__TAURI__.core;

// --- ИНИЦИАЛИЗАЦИЯ ПРИ СТАРТЕ ПРИЛОЖЕНИЯ ---
window.addEventListener("DOMContentLoaded", () => {
  console.log("[📡 UI] Веб-интерфейс загружен. Запуск моста Tauri...");
  
  // Инициализируем элементы управления интерфейса
  setupMessengerUI();
});

// --- ЛОГИКА ИНТЕРФЕЙСА И КНОПОК ---
async function setupMessengerUI() {
  const settingsBtn = document.getElementById('settings-toggle-btn');
  const closeSettingsBtn = document.getElementById('close-settings-btn');
  const settingsModal = document.getElementById('settings-modal');
  const cryptoIdVal = document.getElementById('crypto-id-val');
  const profileDisplayName = document.getElementById('profile-display-name');
  const qrBtn = document.getElementById('qr-btn');
  
  // Поля формы внутри настроек
  const editDisplayName = document.getElementById('edit-display-name') as HTMLInputElement;
  const editUsername = document.getElementById('edit-username') as HTMLInputElement;
  const editBio = document.getElementById('edit-bio') as HTMLTextAreaElement;
  const saveProfileBtn = document.getElementById('save-profile-btn');

  // 1. Открытие настроек при клике на шестеренку
  settingsBtn?.addEventListener('click', () => {
    settingsModal?.classList.add('open');
  });

  // 2. Закрытие настроек при клике на крестик
  closeSettingsBtn?.addEventListener('click', () => {
    settingsModal?.classList.remove('open');
  });

  // 3. Закрытие настроек при клике на темную область вокруг модалки
  window.addEventListener('click', (e) => {
    if (e.target === settingsModal) {
      settingsModal?.classList.remove('open');
    }
  });

  // 4. Загрузка крипто-паспорта (ID) и профиля из бэкенда на Rust
  try {
    const profile = await invoke<UserProfile>('get_my_identity');
    
    if (cryptoIdVal) {
      // Показываем короткую часть ID для красоты, полный оставим в title
      cryptoIdVal.textContent = profile.public_key_hex.substring(0, 16) + "...";
      cryptoIdVal.title = profile.public_key_hex; 
    }
    if (profileDisplayName) {
      profileDisplayName.textContent = profile.display_name || "Anon User";
    }

    if (editDisplayName) editDisplayName.value = profile.display_name || "";
    if (editUsername) editUsername.value = profile.username || "";
    if (editBio) editBio.value = profile.bio || "";

    console.log("[📡 UI] Профиль успешно загружен:", profile);
  } catch (error) {
    console.error("[❌ UI Error] Ошибка загрузки профиля из Rust:", error);
    if (cryptoIdVal) cryptoIdVal.textContent = "Ошибка загрузки ID";
  }

  // 5. Логика для кнопки QR-кода
  qrBtn?.addEventListener('click', () => {
    // Временно выводим сообщение, что команда ушла в бэкенд
    alert("Запрос на генерацию отправлен! Проверьте терминал VS Code — там нарисовался ваш QR-код.");
    
    // Вызываем команду Rust, которая дублирует код в консоль
    invoke('get_my_qr_string').catch((e: any) => console.error(e));
  });

  // 6. Сохранение изменений профиля
  saveProfileBtn?.addEventListener('click', async () => {
    try {
      await invoke('save_user_profile');
      alert("Настройки сохранены!");
      settingsModal?.classList.remove('open');
    } catch (error) {
      console.error("[❌ UI Error] Не удалось сохранить профиль:", error);
    }
  });
}
