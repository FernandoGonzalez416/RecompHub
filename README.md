<div align="center">

# 🎮 RecompHub

**Lanzador de escritorio rápido, ligero y portable para organizar y jugar tus ports y recompilaciones de PC.**

[![Rust](https://img.shields.io/badge/Backend-Rust-dea584?style=flat-square&logo=rust&logoColor=white)](https://www.rust-lang.org/)
[![Tauri v2](https://img.shields.io/badge/Framework-Tauri_v2-24C8DB?style=flat-square&logo=tauri&logoColor=white)](https://v2.tauri.app/)
[![React](https://img.shields.io/badge/UI-React_19_+_TypeScript-61DAFB?style=flat-square&logo=react&logoColor=black)](https://react.dev/)
[![Platform](https://img.shields.io/badge/Platform-Windows_10%2F11-0078D4?style=flat-square&logo=windows&logoColor=white)](#-requisitos)
[![License: MIT](https://img.shields.io/badge/License-MIT-8b5cf6?style=flat-square)](LICENSE)

[Descargar versión portable](https://github.com/FernandoGonzalez416/RecompHub/releases/latest) · [Características](#-características) · [Modo portable](#-modo-portable) · [Compilar desde fuente](#-compilar-desde-el-código-fuente)

</div>

---

## ✨ ¿Qué es RecompHub?

Cuando tienes varios ports nativos y recompilaciones repartidos en distintas carpetas y discos —cada uno con su propia estructura, launcher o acceso directo—, abrirlos y mantenerlos ordenados se vuelve incómodo. **RecompHub** los reúne en una sola biblioteca visual, con descarga automática de carátulas y sinopsis, seguimiento real de procesos y arranque instantáneo desde caché.

> **Nota:** RecompHub es únicamente un lanzador y organizador local. **No incluye ni distribuye juegos, ROMs, dumps ni material con derechos de autor.**

---

## 🚀 Características

- **Detección inteligente de ejecutables y accesos directos**
  - Lector nativo en Rust para archivos `.lnk` (MS-SHLLINK) y `.url` sin invocar PowerShell.
  - Sistema de puntuación que prioriza el *launcher* o ejecutable correcto aunque cada port tenga una estructura distinta (`port\`, `Port\`, `Recomp\`, subcarpetas con versión, o ejecutables dentro de `game\`).
  - Ignora carpetas auxiliares (`backup`, `saves`, `logs`, `dump`, `update`, `pkg`, etc.) y binarios de soporte (`crashpad`, `unins*`, `zig`, `python`, `ninja`, `glslang`, `hactool`, `xdelta`, `*gen.exe`, etc.).
  - Admite tanto **carpetas con colecciones de juegos** como **carpetas de un solo port**, y puedes combinar múltiples rutas a la vez.
  - Guarda todos los candidatos detectados para cambiar el ejecutable en 1 clic desde la ficha del juego (o elegir otro `.exe` manualmente).

- **Carátulas y sinopsis automáticas**
  - Descarga automática de pósters verticales sin necesidad de configurar API keys (**IMDb** con desambiguación por año/plataforma, **Steam Store** con coincidencia exacta y **Wikipedia** como respaldo).
  - Soporte opcional para **SteamGridDB** (añadiendo tu API key gratuita en **Ajustes**), búsqueda de alternativas, URL directa o imagen local.
  - Detección automática de la consola/plataforma del port para elegir la edición y carátula correcta (por ejemplo remakes modernos frente a ediciones originales).
  - Descarga automática de **sinopsis en español** (con respaldo en inglés) desde Wikipedia, con vista expandible y edición manual.

- **Control de ejecución real (`Jugar` / `Detener`)**
  - Monitorea el juego lanzado y cambia dinámicamente el botón a **Detener** (tanto en la tarjeta como en la ficha).
  - Funciona incluso con ports que abren un *launcher* previo y luego generan otro proceso separado dentro de la misma carpeta.
  - Al pulsar **Detener**, cierra el árbol de procesos de forma limpia y silenciosa.

- **Rápido, ligero y optimizado**
  - Backend nativo en **Rust** + **Tauri v2** usando el runtime WebView2 de Windows (sin empaquetar Chromium).
  - Arranque instantáneo desde caché local (`data\library.json`), escaneo no bloqueante en hilo separado (`spawn_blocking`) y ~0% de GPU/CPU en reposo.
  - Animaciones fluidas basadas en compositor GPU con respeto a `prefers-reduced-motion`.
  - Filtros por colección (`Biblioteca`, `Listos`, `Favoritos`, `Recientes`, `Sin carátula`, `Incompletos`, `Ocultos`), por plataforma, ordenamiento y tamaño de carátulas.
  - Atajos de teclado: `/` para enfocar la búsqueda y `Escape` para cerrar ventanas.

---

## 📦 Descarga y uso rápido

1. Descarga `RecompHub-Portable.zip` desde la sección de [**Releases**](https://github.com/FernandoGonzalez416/RecompHub/releases/latest).
2. Extrae la carpeta completa donde prefieras (no requiere instalación).
3. Ejecuta `RecompHub.exe`.
4. Pulsa **Seleccionar carpeta de ports…** y elige tu carpeta principal de juegos (puedes añadir más rutas o ports individuales desde **Ajustes**).
5. ¡Listo! RecompHub detectará tus ejecutables y descargará automáticamente las carátulas y sinopsis.

---

## 🧳 Modo portable

Mientras exista el archivo `portable.txt` (o una carpeta `data\`) junto a `RecompHub.exe`:

- Toda tu biblioteca (`library.json`), favoritos, notas, historial y carátulas (`covers\`) se guardan en la carpeta **`data\`** junto al ejecutable.
- Si mueves la carpeta a otro disco o USB, las rutas de las carátulas se reparan automáticamente.
- Si eliminas `portable.txt` (o si la carpeta no tiene permisos de escritura), los datos se guardan en `%APPDATA%\RecompHub\`.

> **Nota sobre WebView2:** el motor web del sistema operativo mantiene su propia caché interna estándar de Windows en `%LOCALAPPDATA%\com.recomphub.launcher`. Ningún dato de tu biblioteca ni carátula se almacena ahí cuando el modo portable está activo.

---

## 🛠️ Requisitos

- **Windows 10 / 11** (64-bit)
- **Microsoft Edge WebView2 Runtime** (preinstalado en Windows 11 y la mayoría de instalaciones de Windows 10)

Para compilar desde el código fuente además necesitas:
- [Rust](https://www.rust-lang.org/tools/install) (toolchain MSVC)
- [Visual Studio Build Tools](https://visualstudio.microsoft.com/visual-cpp-build-tools/) con *Desarrollo para el escritorio con C++*
- [Node.js](https://nodejs.org/) 18+ y npm

---

## 🧑‍💻 Compilar desde el código fuente

```powershell
# 1. Clonar el repositorio
git clone https://github.com/FernandoGonzalez416/RecompHub.git
cd RecompHub

# 2. Instalar dependencias del frontend
npm install

# 3. Ejecutar en modo desarrollo (recarga en vivo)
.\build.ps1 -Dev

# 4. Compilar ejecutable release optimizado (sin instalador)
.\build.ps1 -NoBundle

# 5. Ejecutar pruebas unitarias del backend Rust
cargo test --manifest-path src-tauri/Cargo.toml --lib
```

El binario compilado se genera en `src-tauri\target\release\recomp-hub.exe`. Para crear una copia portable, renómbralo a `RecompHub.exe` y coloca un archivo vacío `portable.txt` junto a él.

---

## 📁 Estructura del proyecto

```text
RecompHub/
├── src/                        # Frontend React 19 + TypeScript
│   ├── components/
│   │   ├── GameCard.tsx        # Tarjeta de juego con estado y acciones rápidas
│   │   ├── GameModal.tsx       # Ficha detallada (ejecutables, carátula, sinopsis, notas)
│   │   ├── SettingsModal.tsx   # Rutas, modo portable, API key y preferencias
│   │   └── Sidebar.tsx         # Colecciones y acciones principales
│   ├── App.tsx                 # Estado global, filtros, caché y eventos en tiempo real
│   ├── styles.css              # Tema oscuro optimizado para bajo consumo GPU
│   └── types.ts                # Tipos compartidos con el backend
├── src-tauri/                  # Backend nativo en Rust (Tauri v2)
│   ├── src/
│   │   ├── covers.rs           # Descarga de carátulas (SteamGridDB, IMDb, Steam, Wikipedia)
│   │   ├── launcher.rs         # Lanzamiento, monitoreo y detención de procesos
│   │   ├── lib.rs              # Comandos IPC y gestión de estado
│   │   ├── lnk_parser.rs       # Parser nativo de accesos directos .lnk y .url
│   │   ├── models.rs           # Estructuras serializables (serde)
│   │   ├── scanner.rs          # Escáner BFS inteligente y detección de plataforma
│   │   ├── storage.rs          # Persistencia atómica y modo portable
│   │   └── synopsis.rs         # Obtención por lotes de sinopsis (ES / EN)
│   ├── icons/                  # Iconos de la aplicación
│   └── tauri.conf.json         # Configuración de ventana y seguridad Tauri
├── build.ps1                   # Script de compilación en Windows
├── CONTRIBUTING.md             # Guía para contribuciones
└── LICENSE                     # Licencia MIT
```

---

## 🤝 Contribuir

Las contribuciones, reportes de errores y sugerencias son bienvenidos. Revisa [CONTRIBUTING.md](CONTRIBUTING.md) antes de abrir un Pull Request.

---

## 📄 Licencia

Distribuido bajo la licencia **MIT**. Consulta el archivo [LICENSE](LICENSE) para más detalles.
