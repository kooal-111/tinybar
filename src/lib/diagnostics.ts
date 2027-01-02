import { locale } from './i18n';

// Match only diagnostics from IPC. Never translate user text, paths or model output.
const messages = [
  [/PowerToys/i, 'Alt+Space may be in use by PowerToys. Choose another shortcut.', 'Alt+Space ist evtl. durch PowerToys belegt. Andere Tasten wählen.', 'PowerToys puede usar Alt+Espacio. Elige otro atajo.', 'PowerToys 可能占用 Alt+空格，请更换快捷键。'],
  [/сочетани|горяч.*клавиш|хотке|shortcut/i, 'Shortcut unavailable. Check for conflicts or choose a different key.', 'Kürzel nicht verfügbar. Belegung prüfen oder anderes Kürzel wählen.', 'Atajo no disponible. Comprueba los conflictos o elige otro.', '快捷键不可用，请检查冲突或更换快捷键。'],
  [/tesseract/i, 'Install Tesseract and the required language packs.', 'Tesseract und die Sprachpakete installieren.', 'Instala Tesseract y los idiomas necesarios.', '请安装 Tesseract 及所需语言包。'],
  [/ffmpeg/i, 'Check the media file and FFmpeg installation.', 'Mediendatei und FFmpeg-Installation prüfen.', 'Comprueba el archivo y la instalación de FFmpeg.', '请检查媒体文件及 FFmpeg 安装。'],
  [/xdotool|wtype/i, 'Check xdotool on X11 or wtype on Wayland. You can paste manually.', 'xdotool (X11) oder wtype (Wayland) prüfen. Manuell einfügen möglich.', 'Comprueba xdotool (X11) o wtype (Wayland). Puedes pegar manualmente.', '请检查 X11 的 xdotool 或 Wayland 的 wtype，也可手动粘贴。'],
  [/accessibility|универсальн.*доступ/i, 'Allow Accessibility access in System Settings.', 'Bedienungshilfen in den Systemeinstellungen erlauben.', 'Permite el acceso de Accesibilidad en Ajustes del Sistema.', '请在系统设置中允许辅助功能权限。'],
  [/микрофон|устройств.*ввод/i, 'Check the microphone and recording permissions.', 'Mikrofon und Aufnahmeberechtigung prüfen.', 'Comprueba el micrófono y los permisos de grabación.', '请检查麦克风和录音权限。'],
  [/loopback|системн.*звук|WASAPI|источник.*звука/i, 'Check the system audio source and capture permissions.', 'Audioquelle und Aufnahmeberechtigung prüfen.', 'Comprueba el audio del sistema y los permisos de captura.', '请检查系统音源和录制权限。'],
  [/распознать текст|текст не найден|текст.*обнаружен/i, 'No text detected. Select a clearer area.', 'Kein Text erkannt. Deutlicheren Bereich wählen.', 'No se detectó texto. Elige una zona más clara.', '未检测到文本，请选择更清晰的区域。'],
  [/снимок|экран|OCR/i, 'Check screen capture permissions and try selecting the region again.', 'Bildschirmfreigabe prüfen und Bereich neu wählen.', 'Comprueba el permiso de captura y vuelve a seleccionar la zona.', '请检查屏幕录制权限并重新选择区域。'],
  [/выдел|буфер обмена|вставить/i, 'Check the selected text and clipboard access.', 'Textauswahl und Zugriff auf die Zwischenablage prüfen.', 'Comprueba la selección y el acceso al portapapeles.', '请检查选中文本和剪贴板权限。'],
  [/отмен/i, 'Cancelled', 'Abgebrochen', 'Cancelado', '已取消'],
  [/модел|языков.*пак|скачайте|пакет/i, 'Check the required language packs in Settings.', 'Sprachpakete in den Einstellungen prüfen.', 'Comprueba los paquetes de idiomas en Ajustes.', '请在设置中检查所需的语言包。'],
  [/сеть|загруз|скач|обновлен|HTTP/i, 'Check your connection and try again.', 'Verbindung prüfen und erneut versuchen.', 'Comprueba tu conexión e inténtalo de nuevo.', '请检查网络连接并重试。'],
  [/запис|диктов|речь/i, 'Check the recording and try dictating again.', 'Aufnahme prüfen und erneut diktieren.', 'Comprueba la grabación e intenta dictar de nuevo.', '请检查录音并重新听写。'],
  [/файл|формат/i, 'Check the file format and access permissions.', 'Dateiformat und Zugriffsrechte prüfen.', 'Comprueba el formato y los permisos del archivo.', '请检查文件格式和访问权限。'],
] as const;

export function localizedError(message: string, fallback?: string) {
  const language = locale();
  if (language === 'ru' || !message) return message;
  const index = { en: 1, de: 2, es: 3, zh: 4 } as const;
  const row = messages.find(([match]) => match.test(message));
  if (row) return row[index[language]];
  if (!/[а-яё]/i.test(message)) return message;
  return fallback || { en: 'Operation failed. Please try again.', de: 'Vorgang fehlgeschlagen. Bitte erneut versuchen.', es: 'La operación falló. Inténtalo de nuevo.', zh: '操作失败，请重试。' }[language];
}
