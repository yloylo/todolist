// Copies our Android files into the generated project (src-tauri/gen/android,
// which is not in git), and adds the "New task" shortcut to the manifest.
// Run by `npm run android:build` and `npm run android:init`.
const fs = require('fs');
const path = require('path');

const root = path.join(__dirname, '..', 'src-tauri');
const main = path.join(root, 'gen', 'android', 'app', 'src', 'main');
if (!fs.existsSync(main)) {
  console.error('No Android project yet: run `npm run android:init` first.');
  process.exit(1);
}

// Launcher icons, themes, shortcut, MainActivity.
fs.cpSync(path.join(root, 'icons', 'android'), path.join(main, 'res'), { recursive: true });
fs.cpSync(path.join(root, 'android', 'res'), path.join(main, 'res'), { recursive: true });
fs.cpSync(path.join(root, 'android', 'java'), path.join(main, 'java'), { recursive: true });

// The manifest: point the launcher activity at the shortcuts file.
const manifestPath = path.join(main, 'AndroidManifest.xml');
let manifest = fs.readFileSync(manifestPath, 'utf8');
if (!manifest.includes('android.app.shortcuts')) {
  const end = '</intent-filter>';
  const at = manifest.indexOf(end);
  if (at < 0) throw new Error('AndroidManifest.xml: no launcher intent-filter found');
  const meta = '\n            <meta-data android:name="android.app.shortcuts" android:resource="@xml/shortcuts" />';
  manifest = manifest.slice(0, at + end.length) + meta + manifest.slice(at + end.length);
  fs.writeFileSync(manifestPath, manifest);
}
console.log('Android files are ready.');
