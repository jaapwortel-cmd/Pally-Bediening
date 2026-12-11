; Installatieprogramma voor Pally Bediening (Inno Setup 6), in het Nederlands en het Engels.
; Gemaakt door .github/workflows/build.yml: ISCC /DVersie=0.0.0.4 installer\PallyBediening.iss
; Installeert voor de huidige gebruiker in %LOCALAPPDATA%\Programs\Pally Bediening (geen beheerdersrechten nodig).
; Werken op het inlogscherm (de service) zet je later aan in het programma zelf; dan vraagt Windows één keer toestemming.
; De gekozen taal komt in taal.txt.

#ifndef Versie
  #define Versie "0.0.0.4"
#endif

[Setup]
AppId={{5C1E7A2B-9D44-4B8E-A3F0-2E6B91D7C4A8}
AppName=Pally Bediening
AppVersion={#Versie}
AppVerName=Pally Bediening {#Versie}
AppPublisher=Jaap Wortel
VersionInfoVersion={#Versie}
DefaultDirName={localappdata}\Programs\Pally Bediening
DefaultGroupName=Pally Bediening
DisableProgramGroupPage=yes
DisableWelcomePage=yes
DisableDirPage=yes
DisableReadyPage=yes
DisableReadyMemo=yes
; Jaaps wens (7 dec 2026): zo min mogelijk drukken. Alle keuzes op één scherm (vakjes), focus meteen op Installeren,
; geen klaar-scherm (daar zei JAWS "2 van 2" bij één vakje). Starten na het installeren is ook een vakje.
DisableFinishedPage=yes
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
OutputDir=..
OutputBaseFilename=Pally Bediening {#Versie} installatie
SetupIconFile=..\icons\icon.ico
UninstallDisplayIcon={app}\PallyBediening.exe
UninstallDisplayName=Pally Bediening
ShowLanguageDialog=yes
LanguageDetectionMethod=none
UsePreviousLanguage=no
Compression=lzma2
SolidCompression=yes
WizardStyle=modern
; Draait Pally Bediening nog, dan sluit het installatieprogramma het zonder extra vraag.
CloseApplications=force
RestartApplications=no

[Languages]
Name: "nl"; MessagesFile: "compiler:Languages\Dutch.isl"
Name: "en"; MessagesFile: "compiler:Default.isl"

[CustomMessages]
nl.Handleiding=Handleiding
en.Handleiding=Manual
nl.Bureaublad=Een snelkoppeling op het bureaublad zetten
en.Bureaublad=Put a shortcut on the desktop
nl.StartMenu=Een snelkoppeling in het Startmenu zetten
en.StartMenu=Put a shortcut in the Start menu
nl.NuStarten=Pally Bediening starten na het installeren
en.NuStarten=Start Pally Bediening after installing

[Tasks]
; Zonder kopje erboven: dan leest de schermlezer elk vakje gewoon voor. Alle drie staan standaard aan.
Name: "bureaublad"; Description: "{cm:Bureaublad}"
Name: "startmenu"; Description: "{cm:StartMenu}"
Name: "starten"; Description: "{cm:NuStarten}"

[InstallDelete]
Type: files; Name: "{app}\PallyBediening.exe"
Type: files; Name: "{app}\PallyBediening.exe.vorige"
Type: files; Name: "{app}\*.txt"
Type: files; Name: "{app}\*.md"
Type: filesandordirs; Name: "{group}"

[UninstallRun]
; De service en de opstarttaak weghalen, als die er zijn (vraagt dan om toestemming van Windows).
Filename: "{app}\PallyBediening.exe"; Parameters: "--verwijder-alles"; Flags: runhidden waituntilterminated skipifdoesntexist; RunOnceId: "VerwijderAlles"

[UninstallDelete]
Type: filesandordirs; Name: "{app}"

[Files]
Source: "..\installatiemap\*"; DestDir: "{app}"; Flags: ignoreversion recursesubdirs createallsubdirs

[Icons]
Name: "{group}\Pally Bediening"; Filename: "{app}\PallyBediening.exe"; Tasks: startmenu
Name: "{group}\{cm:Handleiding}"; Filename: "{app}\{code:HandleidingNaam}"; Tasks: startmenu
Name: "{group}\{cm:UninstallProgram,Pally Bediening}"; Filename: "{uninstallexe}"; Tasks: startmenu
Name: "{userdesktop}\Pally Bediening"; Filename: "{app}\PallyBediening.exe"; Tasks: bureaublad

[Run]
Filename: "{app}\PallyBediening.exe"; Flags: nowait skipifsilent; Tasks: starten; BeforeInstall: SchrijfTaal

[Code]
// De focus meteen op Installeren; de vakjes bereik je met Shift+Tab.
// Alleen als de knop zichtbaar en bruikbaar is (anders: "Cannot focus a disabled or invisible window").
procedure CurPageChanged(CurPageID: Integer);
begin
  if (CurPageID = wpSelectTasks) and WizardForm.NextButton.Visible and WizardForm.NextButton.Enabled then
    WizardForm.ActiveControl := WizardForm.NextButton;
end;

function HandleidingNaam(Param: String): String;
begin
  if ActiveLanguage = 'en' then Result := 'Manual-English.md' else Result := 'Handleiding.md';
end;

// De gekozen taal voor het programma, vóór het starten (en ook bij stil installeren).
procedure SchrijfTaal;
begin
  SaveStringToFile(ExpandConstant('{app}\taal.txt'), ActiveLanguage, False);
end;

procedure CurStepChanged(CurStep: TSetupStep);
begin
  if CurStep = ssPostInstall then
    SchrijfTaal;
end;
