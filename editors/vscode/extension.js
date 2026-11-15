const vscode = require('vscode');
const path = require('path');
const fs = require('fs');

let terminal = null;

function getTerminal() {
    if (!terminal || terminal.exitStatus !== undefined) {
        const home = process.env.USERPROFILE || process.env.HOME || '';
        const salivoBinDir = path.join(home, '.salivo', 'bin');
        const currentPath = process.env.PATH || '';
        terminal = vscode.window.createTerminal({
            name: "Salivo",
            env: {
                PATH: `${salivoBinDir};${currentPath}`
            }
        });
    }
    return terminal;
}

function getActiveSalivoDoc() {
    const editor = vscode.window.activeTextEditor;
    if (!editor) {
        vscode.window.showErrorMessage('No active Salivo file open.');
        return null;
    }
    const document = editor.document;
    if (document.languageId !== 'salivo' && !document.fileName.endsWith('.sal') && !document.fileName.endsWith('.sf')) {
        vscode.window.showWarningMessage('The active file is not a Salivo source file (.sal / .sf).');
        return null;
    }
    return document;
}

const cp = require('child_process');

/// A tool as typed into the Salivo terminal. A quoted path is only a string to PowerShell (the
/// default Windows terminal), which then fails with "Unexpected token 'run'"; the call operator
/// `&` makes it a command there. Other shells take the quoted path as is.
function shellCommand(exePath) {
    const quoted = `"${exePath}"`;
    return /pwsh|powershell/i.test(vscode.env.shell || '') ? `& ${quoted}` : quoted;
}

function getSalivoBin(binName) {
    const config = vscode.workspace.getConfiguration('salivo');
    let custom = '';
    if (binName === 'sf') custom = config.get('executablePath', '');
    else if (binName === 'salivofmt') custom = config.get('formatterPath', '');
    else if (binName === 'salivolint') custom = config.get('linterPath', '');
    else if (binName === 'spm') custom = config.get('packageManagerPath', '');
    else if (binName === 'salivo-lsp') custom = config.get('lspPath', '');

    if (custom && fs.existsSync(custom)) {
        return shellCommand(custom);
    }

    const ext = process.platform === 'win32' ? '.exe' : '';
    const home = process.env.USERPROFILE || process.env.HOME || '';
    const localBin = path.join(home, '.salivo', 'bin', binName + ext);
    if (fs.existsSync(localBin)) {
        return shellCommand(localBin);
    }
    return binName;
}

function getSalivoBinPath(binName) {
    const config = vscode.workspace.getConfiguration('salivo');
    let custom = '';
    if (binName === 'salivofmt') custom = config.get('formatterPath', '');
    if (custom && fs.existsSync(custom)) {
        return custom;
    }
    const ext = process.platform === 'win32' ? '.exe' : '';
    const home = process.env.USERPROFILE || process.env.HOME || '';
    const localBin = path.join(home, '.salivo', 'bin', binName + ext);
    if (fs.existsSync(localBin)) {
        return localBin;
    }
    return binName;
}

let hasPromptedSdk = false;

function isBinaryAvailable(binName) {
    const config = vscode.workspace.getConfiguration('salivo');
    let custom = '';
    if (binName === 'sf') custom = config.get('executablePath', '');
    else if (binName === 'salivofmt') custom = config.get('formatterPath', '');
    else if (binName === 'salivolint') custom = config.get('linterPath', '');
    else if (binName === 'spm') custom = config.get('packageManagerPath', '');

    if (custom && fs.existsSync(custom)) {
        return true;
    }

    const ext = process.platform === 'win32' ? '.exe' : '';
    const home = process.env.USERPROFILE || process.env.HOME || '';
    const localBin = path.join(home, '.salivo', 'bin', binName + ext);
    if (fs.existsSync(localBin)) {
        return true;
    }

    const envPath = process.env.PATH || '';
    const pathDirs = envPath.split(path.delimiter);
    for (const dir of pathDirs) {
        if (!dir) continue;
        const full = path.join(dir, binName + ext);
        if (fs.existsSync(full)) {
            return true;
        }
    }
    return false;
}

function promptInstallSdk(requiredBin = 'sf') {
    vscode.window.showWarningMessage(
        `Salivo toolchain (${requiredBin}) is not detected on your system. Install the Salivo SDK to build, run, format, and check code.`,
        'Install Salivo SDK',
        'Download from GitHub',
        'Learn More'
    ).then(choice => {
        if (choice === 'Install Salivo SDK') {
            installSalivoSdk();
        } else if (choice === 'Download from GitHub') {
            vscode.env.openExternal(vscode.Uri.parse('https://github.com/Serion89/salivo-sdk-public/releases/latest'));
        } else if (choice === 'Learn More') {
            vscode.env.openExternal(vscode.Uri.parse('https://github.com/Serion89/salivo-sdk-public#readme'));
        }
    });
}

function installSalivoSdk() {
    if (process.platform === 'win32') {
        // An explicit PowerShell terminal runs the script as sent; nesting it in powershell -Command "..."
        // would let the user's own shell expand $url, $zip, ... to nothing first
        const installTerminal = vscode.window.createTerminal({
            name: 'Salivo SDK Installer',
            shellPath: 'powershell.exe',
            shellArgs: ['-NoProfile', '-ExecutionPolicy', 'Bypass'],
        });
        installTerminal.show();
        installTerminal.sendText([
            "Write-Host '==> Finding the latest Salivo SDK...' -ForegroundColor Cyan",
            '[Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12',
            "$rel = Invoke-RestMethod -Uri 'https://api.github.com/repos/Serion89/salivo-sdk-public/releases/latest'",
            "$url = ($rel.assets | Where-Object { $_.name -like '*windows-x64.zip' } | Select-Object -First 1).browser_download_url",
            "Write-Host ('==> ' + $rel.tag_name + ': ' + $url) -ForegroundColor Cyan",
            "$zip = Join-Path $env:TEMP 'salivo-sdk.zip'",
            "$dest = Join-Path $env:TEMP 'salivo-sdk-setup'",
            'Invoke-WebRequest -Uri $url -OutFile $zip',
            'Expand-Archive -Path $zip -DestinationPath $dest -Force',
            "$setup = Get-ChildItem -Path $dest -Filter 'Salivo Setup.exe' -Recurse | Select-Object -First 1",
            "if ($setup) { Start-Process -FilePath $setup.FullName -Wait } else { & (Get-ChildItem -Path $dest -Filter 'install.ps1' -Recurse | Select-Object -First 1).FullName }",
            "Write-Host '==> Done. Open a .sal file and press Ctrl+F5.' -ForegroundColor Green",
        ].join('; '));
    } else {
        const installTerminal = vscode.window.createTerminal({ name: 'Salivo SDK Installer' });
        installTerminal.show();
        installTerminal.sendText(`sh -c 'echo "==> Downloading latest Salivo SDK for Linux..."; ` +
            `url=$(curl -sSL https://api.github.com/repos/Serion89/salivo-sdk-public/releases/latest | grep -o "https://[^\\"]*linux-x64.tar.gz" | head -n 1) && ` +
            `curl -sSL "$url" -o /tmp/salivo-sdk.tar.gz && rm -rf /tmp/salivo-sdk && mkdir -p /tmp/salivo-sdk && ` +
            `tar -xzf /tmp/salivo-sdk.tar.gz -C /tmp/salivo-sdk && sh /tmp/salivo-sdk/*/install.sh'`);
    }
}

let lspClient = null;

/// Starts salivo-lsp over stdio (live diagnostics, hover, go-to-definition, ...). A missing
/// server or a failed start is silent.
function startLsp(context) {
    try {
        if (!vscode.workspace.getConfiguration('salivo').get('lsp.enabled', true)) return;
        const { LanguageClient } = require('vscode-languageclient/node');
        const config = vscode.workspace.getConfiguration('salivo');
        const ext = process.platform === 'win32' ? '.exe' : '';
        const home = process.env.USERPROFILE || process.env.HOME || '';
        const custom = config.get('lspPath', '');
        const local = path.join(home, '.salivo', 'bin', 'salivo-lsp' + ext);
        const server = custom && fs.existsSync(custom) ? custom : (fs.existsSync(local) ? local : '');
        if (!server) return;
        lspClient = new LanguageClient('salivo', 'Salivo Language Server',
            { command: server, args: [] },
            {
                documentSelector: [{ scheme: 'file', language: 'salivo' }],
                // The extension already provides formatting through salivofmt.
                middleware: { provideDocumentFormattingEdits: () => undefined },
                revealOutputChannelOn: 4,
            });
        lspClient.start().catch(() => { lspClient = null; });
        context.subscriptions.push({ dispose: () => { if (lspClient) lspClient.stop().catch(() => {}); } });
    } catch (e) {
        lspClient = null;
    }
}

function activate(context) {
    startLsp(context);
    // Check if Salivo SDK is present on startup
    if (!hasPromptedSdk && !isBinaryAvailable('sf')) {
        hasPromptedSdk = true;
        setTimeout(() => {
            promptInstallSdk('sf');
        }, 1500);
    }

    // 0. Install SDK Command
    const installSdkCmd = vscode.commands.registerCommand('salivo.installSdk', () => {
        installSalivoSdk();
    });

    // 1. Run Salivo File Command (sf run <file>)
    const runFileCmd = vscode.commands.registerCommand('salivo.runFile', () => {
        if (!isBinaryAvailable('sf')) {
            promptInstallSdk('sf');
            return;
        }

        const document = getActiveSalivoDoc();
        if (!document) return;

        document.save().then(() => {
            const filePath = document.fileName;
            const isNew = (!terminal || terminal.exitStatus !== undefined);
            const term = getTerminal();
            term.show(false);
            const delay = isNew ? 500 : 50;
            setTimeout(() => {
                term.sendText(`${getSalivoBin('sf')} run "${filePath}"`);
            }, delay);
        });
    });

    // 2. Build Salivo File Command (sf build <file>)
    const buildFileCmd = vscode.commands.registerCommand('salivo.buildFile', () => {
        if (!isBinaryAvailable('sf')) {
            promptInstallSdk('sf');
            return;
        }

        const document = getActiveSalivoDoc();
        if (!document) return;

        document.save().then(() => {
            const filePath = document.fileName;
            const isNew = (!terminal || terminal.exitStatus !== undefined);
            const term = getTerminal();
            term.show(false);
            const delay = isNew ? 500 : 50;
            setTimeout(() => {
                term.sendText(`${getSalivoBin('sf')} build "${filePath}"`);
            }, delay);
        });
    });

    // 3. Check Salivo File Command (sf check <file>)
    const checkFileCmd = vscode.commands.registerCommand('salivo.checkFile', () => {
        if (!isBinaryAvailable('sf')) {
            promptInstallSdk('sf');
            return;
        }

        const document = getActiveSalivoDoc();
        if (!document) return;

        document.save().then(() => {
            const filePath = document.fileName;
            const isNew = (!terminal || terminal.exitStatus !== undefined);
            const term = getTerminal();
            term.show(false);
            const delay = isNew ? 500 : 50;
            setTimeout(() => {
                term.sendText(`${getSalivoBin('sf')} check "${filePath}"`);
            }, delay);
        });
    });

    // 4. Format Salivo File Command (salivofmt -w <file>)
    const formatFileCmd = vscode.commands.registerCommand('salivo.formatFile', () => {
        if (!isBinaryAvailable('salivofmt') && !isBinaryAvailable('sf')) {
            promptInstallSdk('salivofmt');
            return;
        }

        const document = getActiveSalivoDoc();
        if (!document) return;

        document.save().then(() => {
            const filePath = document.fileName;
            const term = getTerminal();
            term.show();
            term.sendText(`${getSalivoBin('salivofmt')} -w "${filePath}"`);
        });
    });

    // 5. Lint Salivo File Command (salivolint <file>)
    const lintFileCmd = vscode.commands.registerCommand('salivo.lintFile', () => {
        if (!isBinaryAvailable('salivolint') && !isBinaryAvailable('sf')) {
            promptInstallSdk('salivolint');
            return;
        }

        const document = getActiveSalivoDoc();
        if (!document) return;

        document.save().then(() => {
            const filePath = document.fileName;
            const term = getTerminal();
            term.show();
            term.sendText(`${getSalivoBin('salivolint')} "${filePath}"`);
        });
    });

    // 6. Test Salivo Package Command (spm test)
    const testFileCmd = vscode.commands.registerCommand('salivo.testFile', () => {
        if (!isBinaryAvailable('spm') && !isBinaryAvailable('sf')) {
            promptInstallSdk('spm');
            return;
        }

        const editor = vscode.window.activeTextEditor;
        let cwd = "";
        if (editor) {
            cwd = path.dirname(editor.document.fileName);
        } else if (vscode.workspace.workspaceFolders && vscode.workspace.workspaceFolders.length > 0) {
            cwd = vscode.workspace.workspaceFolders[0].uri.fsPath;
        }

        const term = getTerminal();
        term.show();
        const spmBin = getSalivoBin('spm');
        if (cwd) {
            term.sendText(`cd "${cwd}"; ${spmBin} test`);
        } else {
            term.sendText(`${spmBin} test`);
        }
    });

    // 7. Native Document Formatting Provider (Shift+Alt+F & Format on Save)
    const formattingProvider = vscode.languages.registerDocumentFormattingEditProvider('salivo', {
        provideDocumentFormattingEdits(document) {
            return new Promise((resolve) => {
                if (!isBinaryAvailable('salivofmt')) {
                    resolve([]);
                    return;
                }

                const text = document.getText();
                const binToRun = getSalivoBinPath('salivofmt');

                const proc = cp.spawn(binToRun, ['--stdin'], { windowsHide: true });
                let stdout = '';
                let stderr = '';
                proc.stdout.on('data', (chunk) => { stdout += chunk; });
                proc.stderr.on('data', (chunk) => { stderr += chunk; });
                proc.on('close', (code) => {
                    if (code === 0 && stdout.length > 0 && stdout !== text) {
                        const fullRange = new vscode.Range(
                            document.positionAt(0),
                            document.positionAt(text.length)
                        );
                        resolve([vscode.TextEdit.replace(fullRange, stdout)]);
                    } else {
                        resolve([]);
                    }
                });
                proc.on('error', () => {
                    resolve([]);
                });
                proc.stdin.write(text);
                proc.stdin.end();
            });
        }
    });

    context.subscriptions.push(
        installSdkCmd,
        runFileCmd,
        buildFileCmd,
        checkFileCmd,
        formatFileCmd,
        lintFileCmd,
        testFileCmd,
        formattingProvider
    );
}

function deactivate() {
    if (terminal) {
        terminal.dispose();
    }
}

module.exports = {
    activate,
    deactivate
};

