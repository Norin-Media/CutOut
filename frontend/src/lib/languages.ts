export type Language = 'en' | 'sv' | 'de'

export const languageNames: Record<Language, string> = {
  en: 'English',
  sv: 'Svenska',
  de: 'Deutsch',
}

export function readLanguage(value: unknown): Language {
  return value === 'sv' || value === 'de' ? value : 'en'
}

const en = {
  saving: 'Saving…',
  language: 'Language', windowTitle: 'CutOut by Norin Media',
  drop: 'Drop images or browse', file: 'File', files: 'files', oneFile: 'file', output: 'Output',
  transparent: 'Transparent', colored: 'Colored', colorPicker: 'Background colour',
  shadow: 'Shadow', off: 'Off', dropShadow: 'Drop shadow', depth: 'Depth', under: 'Under', opacity: 'Opacity',
  full: 'Full size', custom: 'Custom', width: 'Width', height: 'Height', widthShort: 'W', heightShort: 'H',
  psdHint: 'Layered PSD with a background, a shadow and a subject with an editable mask',
  folder: 'Output to folder', folderHint: 'Write every finished file straight into a folder',
  chooseFolder: 'Choose the output folder', changeFolder: 'Click to change folder', browse: 'Browse…',
  clear: 'Clear list', removeFromList: 'Remove from list', start: 'Start', about: 'About CutOut',
  description: 'Remove backgrounds privately on this device. Your images stay here. No account needed.',
  processing: 'Processing…', failed: 'Failed', saveFile: 'Save file', saved: 'saved', format: 'Output format',
  modelReady: 'Model ready', modelMissing: 'Model missing', checking: 'Checking…', modelBundleMissing: 'Model bundle missing',
  modelIntro: 'Download the AI model (~1.4 GB) once to use CutOut offline.',
  downloadModel: 'Download model', verifying: 'Verifying checksum…', cancel: 'Cancel', target: 'Target folder',
  needModel: 'Choose “Download model” at the top of the window to install the model.',
  downloadError: 'Model download failed', saveError: 'Could not save the file', noResult: 'No cutout available',
  engineError: 'Could not start the image engine', saveAs: 'Save image as', background: 'Background', subject: 'Subject',
}

const sv: typeof en = {
  saving: 'Sparar…',
  language: 'Språk', windowTitle: 'CutOut från Norin Media',
  drop: 'Släpp bilder här eller välj filer', file: 'Fil', files: 'filer', oneFile: 'fil', output: 'Resultat',
  transparent: 'Transparent', colored: 'Färgad', colorPicker: 'Bakgrundsfärg',
  shadow: 'Skugga', off: 'Av', dropShadow: 'Slagskugga', depth: 'Djup', under: 'Under motivet', opacity: 'Opacitet',
  full: 'Full storlek', custom: 'Anpassad', width: 'Bredd', height: 'Höjd', widthShort: 'B', heightShort: 'H',
  psdHint: 'PSD med separata lager för bakgrund, skugga och motiv. Motivets mask går att redigera.',
  folder: 'Spara i mapp', folderHint: 'Spara varje färdig bild direkt i en mapp',
  chooseFolder: 'Välj mapp för färdiga bilder', changeFolder: 'Klicka för att byta mapp', browse: 'Bläddra…',
  clear: 'Rensa listan', removeFromList: 'Ta bort från listan', start: 'Starta', about: 'Om CutOut',
  description: 'Ta bort bakgrunden direkt på din dator. Dina bilder stannar här och du behöver inget konto.',
  processing: 'Bearbetar…', failed: 'Misslyckades', saveFile: 'Spara fil', saved: 'sparad', format: 'Filformat',
  modelReady: 'Modellen är redo', modelMissing: 'Modellen saknas', checking: 'Kontrollerar…', modelBundleMissing: 'Modellen saknas',
  modelIntro: 'Ladda ner AI-modellen (cirka 1,4 GB) en gång för att använda CutOut offline.',
  downloadModel: 'Ladda ner modellen', verifying: 'Kontrollerar kontrollsumman…', cancel: 'Avbryt', target: 'Målmapp',
  needModel: 'Välj ”Ladda ner modellen” högst upp i fönstret för att installera modellen.',
  downloadError: 'Det gick inte att ladda ner modellen', saveError: 'Det gick inte att spara filen', noResult: 'Ingen frilagd bild tillgänglig',
  engineError: 'Det gick inte att starta bildbehandlingen', saveAs: 'Spara bild som', background: 'Bakgrund', subject: 'Motiv',
}

const de: typeof en = {
  saving: 'Wird gespeichert…',
  language: 'Sprache', windowTitle: 'CutOut von Norin Media',
  drop: 'Bilder hier ablegen oder Dateien auswählen', file: 'Datei', files: 'Dateien', oneFile: 'Datei', output: 'Ausgabe',
  transparent: 'Transparent', colored: 'Farbig', colorPicker: 'Hintergrundfarbe',
  shadow: 'Schatten', off: 'Aus', dropShadow: 'Schlagschatten', depth: 'Tiefe', under: 'Unter dem Motiv', opacity: 'Deckkraft',
  full: 'Originalgröße', custom: 'Eigene Größe', width: 'Breite', height: 'Höhe', widthShort: 'B', heightShort: 'H',
  psdHint: 'PSD mit separaten Ebenen für Hintergrund, Schatten und Motiv. Die Maske des Motivs lässt sich bearbeiten.',
  folder: 'In Ordner speichern', folderHint: 'Jedes fertige Bild direkt in einem Ordner speichern',
  chooseFolder: 'Ausgabeordner auswählen', changeFolder: 'Klicken, um den Ordner zu wechseln', browse: 'Auswählen…',
  clear: 'Liste leeren', removeFromList: 'Aus der Liste entfernen', start: 'Starten', about: 'Über CutOut',
  description: 'Entferne Hintergründe direkt auf deinem Gerät. Deine Bilder bleiben hier. Du brauchst kein Konto.',
  processing: 'Wird verarbeitet…', failed: 'Fehlgeschlagen', saveFile: 'Datei speichern', saved: 'gespeichert', format: 'Dateiformat',
  modelReady: 'Modell bereit', modelMissing: 'Modell fehlt', checking: 'Wird geprüft…', modelBundleMissing: 'Modell fehlt',
  modelIntro: 'Lade das KI-Modell (ca. 1,4 GB) einmal herunter, um CutOut offline zu nutzen.',
  downloadModel: 'Modell herunterladen', verifying: 'Prüfsumme wird geprüft…', cancel: 'Abbrechen', target: 'Zielordner',
  needModel: 'Wähle oben im Fenster „Modell herunterladen“, um das Modell zu installieren.',
  downloadError: 'Modell konnte nicht heruntergeladen werden', saveError: 'Datei konnte nicht gespeichert werden', noResult: 'Kein freigestelltes Bild verfügbar',
  engineError: 'Bildverarbeitung konnte nicht gestartet werden', saveAs: 'Bild speichern unter', background: 'Hintergrund', subject: 'Motiv',
}

export const messages = { en, sv, de }
