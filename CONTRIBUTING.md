# Contribuir a RecompHub

¡Gracias por tu interés en mejorar **RecompHub**!

## Flujo de trabajo
1. Haz un **fork** del repositorio y crea una rama descriptiva:
   ```bash
   git checkout -b feat/mi-mejora
   ```
2. Realiza tus cambios siguiendo el estilo del proyecto:
   - Backend en Rust (`src-tauri/src/`): código claro, sin rutas personales ni llamadas bloqueantes en comandos `async`.
   - Frontend en React/TypeScript (`src/`): respeta `strict: true` en TypeScript y evita `backdrop-filter: blur` o animaciones pesadas en reposo para mantener el uso de GPU en ~0%.
3. Verifica que todo compile y las pruebas pasen:
   ```powershell
   npm run build
   cargo test --manifest-path src-tauri/Cargo.toml --lib
   ```
4. Abre un **Pull Request** describiendo claramente qué problema resuelve o qué funcionalidad agrega.

## Reportar errores o sugerencias
Abre un Issue indicando:
- Versión de RecompHub y Windows.
- Qué ocurrió y qué esperabas que ocurriera.
- Si es un problema de detección de un port, comparte el árbol de carpetas (sin archivos con copyright ni rutas sensibles).
