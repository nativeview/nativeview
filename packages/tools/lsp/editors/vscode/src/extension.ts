import * as fs from "fs";
import * as path from "path";
import * as vscode from "vscode";
import {
  LanguageClient,
  LanguageClientOptions,
  ServerOptions,
  State,
  TransportKind,
} from "vscode-languageclient/node";

interface ResolvedServer {
  command: string;
  args: string[];
  source: string;
}

const CLIENT_ID = "nativeview.lsp";

let client: LanguageClient | undefined;
let activeServer: ResolvedServer | undefined;
let outputChannel: vscode.OutputChannel | undefined;
let lifecycleQueue: Promise<void> = Promise.resolve();

function enqueueLifecycle<T>(operation: () => Promise<T>): Promise<T> {
  const run = lifecycleQueue.then(operation, operation);
  lifecycleQueue = run.then(
    () => undefined,
    () => undefined,
  );
  return run;
}

function executableName(base: string): string {
  if (process.platform === "win32" && !base.toLowerCase().endsWith(".exe")) {
    return `${base}.exe`;
  }
  return base;
}

function isExecutableFile(candidate: string): boolean {
  try {
    const stat = fs.statSync(candidate);
    if (!stat.isFile()) {
      return false;
    }
    if (process.platform === "win32") {
      return true;
    }
    fs.accessSync(candidate, fs.constants.X_OK);
    return true;
  } catch {
    return false;
  }
}

function resolveExecutableCandidate(candidate: string): string | undefined {
  if (isExecutableFile(candidate)) {
    return candidate;
  }
  const withExt = executableName(candidate);
  if (withExt !== candidate && isExecutableFile(withExt)) {
    return withExt;
  }
  return undefined;
}

function findOnPath(binary: string): string | undefined {
  const pathEnv = process.env.PATH ?? "";
  const binName = executableName(binary);
  for (const dir of pathEnv.split(path.delimiter)) {
    if (!dir) {
      continue;
    }
    const full = path.join(dir, binName);
    if (isExecutableFile(full)) {
      return full;
    }
  }
  return undefined;
}

function hasPathSeparator(value: string): boolean {
  return value.includes("/") || value.includes("\\");
}

function resolveConfiguredPath(configuredPath: string): ResolvedServer | undefined {
  const config = vscode.workspace.getConfiguration("nativeview.lsp");
  const extraArgs = config.get<string[]>("args") ?? [];

  if (path.isAbsolute(configuredPath)) {
    const resolved = resolveExecutableCandidate(configuredPath);
    if (resolved) {
      return {
        command: resolved,
        args: [...extraArgs],
        source: "settings (nativeview.lsp.path)",
      };
    }
    return undefined;
  }

  for (const folder of vscode.workspace.workspaceFolders ?? []) {
    const candidate = path.resolve(folder.uri.fsPath, configuredPath);
    const resolved = resolveExecutableCandidate(candidate);
    if (resolved) {
      return {
        command: resolved,
        args: [...extraArgs],
        source: "settings (nativeview.lsp.path relative to workspace)",
      };
    }
  }

  if (!hasPathSeparator(configuredPath)) {
    const onPath = findOnPath(configuredPath);
    if (onPath) {
      return {
        command: onPath,
        args: [...extraArgs],
        source: "settings (nativeview.lsp.path via PATH)",
      };
    }
  }

  return undefined;
}

function resolveServer(): ResolvedServer | undefined {
  const config = vscode.workspace.getConfiguration("nativeview.lsp");
  const configuredPath = (config.get<string>("path") ?? "").trim();
  const extraArgs = config.get<string[]>("args") ?? [];

  if (configuredPath.length > 0) {
    return resolveConfiguredPath(configuredPath);
  }

  const lspBin = executableName("nativeview-lsp");
  for (const folder of vscode.workspace.workspaceFolders ?? []) {
    for (const profile of ["release", "debug"]) {
      const candidate = path.join(folder.uri.fsPath, "target", profile, lspBin);
      if (isExecutableFile(candidate)) {
        return {
          command: candidate,
          args: [...extraArgs],
          source: `workspace target/${profile}`,
        };
      }
    }
  }

  const globalLsp = findOnPath("nativeview-lsp");
  if (globalLsp) {
    return {
      command: globalLsp,
      args: [...extraArgs],
      source: "PATH (nativeview-lsp)",
    };
  }

  return undefined;
}

async function stopClientInternal(): Promise<void> {
  if (!client) {
    activeServer = undefined;
    return;
  }
  const current = client;
  client = undefined;
  activeServer = undefined;
  try {
    if (current.state === State.Running) {
      await current.stop();
    } else {
      await current.dispose();
    }
  } catch (err) {
    outputChannel?.appendLine(`Error stopping nativeview-lsp: ${String(err)}`);
  }
}

async function startClientInternal(): Promise<void> {
  const config = vscode.workspace.getConfiguration("nativeview.lsp");
  if (!config.get<boolean>("enable", true)) {
    outputChannel?.appendLine("nativeview.lsp.enable is false; server not started.");
    return;
  }

  const resolved = resolveServer();
  if (!resolved) {
    const choice = await vscode.window.showErrorMessage(
      "NativeView LSP (`nativeview-lsp`) was not found. Install `nativeview-lsp` or set `nativeview.lsp.path`.",
      "Open Settings",
    );
    if (choice === "Open Settings") {
      await vscode.commands.executeCommand(
        "workbench.action.openSettings",
        "nativeview.lsp.path",
      );
    }
    return;
  }

  outputChannel?.appendLine(
    `Starting NativeView LSP: ${resolved.command} ${resolved.args.join(" ")} (${resolved.source})`,
  );

  const serverOptions: ServerOptions = {
    run: {
      command: resolved.command,
      args: resolved.args,
      transport: TransportKind.stdio,
    },
    debug: {
      command: resolved.command,
      args: resolved.args,
      transport: TransportKind.stdio,
    },
  };

  const clientOptions: LanguageClientOptions = {
    documentSelector: [
      { scheme: "file", language: "rust" },
      { scheme: "untitled", language: "rust" },
    ],
    outputChannel,
    traceOutputChannel: outputChannel,
  };

  const nextClient = new LanguageClient(
    CLIENT_ID,
    "NativeView Language Server",
    serverOptions,
    clientOptions,
  );

  try {
    await nextClient.start();
    client = nextClient;
    activeServer = resolved;
  } catch (err) {
    outputChannel?.appendLine(`Failed to start nativeview-lsp: ${String(err)}`);
    try {
      await nextClient.dispose();
    } catch {
      // Ignore secondary disposal failures after a failed start.
    }
    client = undefined;
    activeServer = undefined;
    void vscode.window.showErrorMessage(
      `Failed to start NativeView LSP (${resolved.command}): ${String(err)}`,
    );
  }
}

async function restartClient(): Promise<void> {
  await enqueueLifecycle(async () => {
    await stopClientInternal();
    await startClientInternal();
  });
}

export async function activate(context: vscode.ExtensionContext): Promise<void> {
  outputChannel = vscode.window.createOutputChannel("NativeView LSP");
  context.subscriptions.push(outputChannel);
  context.subscriptions.push({
    dispose: () => {
      void enqueueLifecycle(stopClientInternal);
    },
  });

  context.subscriptions.push(
    vscode.commands.registerCommand("nativeview.lsp.restart", async () => {
      await restartClient();
      if (client && client.state === State.Running && activeServer) {
        void vscode.window.showInformationMessage(
          `NativeView LSP restarted (${activeServer.command}).`,
        );
      }
    }),
  );

  context.subscriptions.push(
    vscode.commands.registerCommand("nativeview.lsp.status", () => {
      if (client && client.state === State.Running && activeServer) {
        const cmd = [activeServer.command, ...activeServer.args].join(" ");
        void vscode.window.showInformationMessage(
          `NativeView LSP running: ${cmd} (${activeServer.source})`,
        );
      } else {
        void vscode.window.showWarningMessage("NativeView LSP is not running.");
      }
    }),
  );

  context.subscriptions.push(
    vscode.workspace.onDidChangeConfiguration((event) => {
      if (
        event.affectsConfiguration("nativeview.lsp.enable") ||
        event.affectsConfiguration("nativeview.lsp.path") ||
        event.affectsConfiguration("nativeview.lsp.args")
      ) {
        void restartClient();
      }
    }),
  );

  await enqueueLifecycle(startClientInternal);
}

export async function deactivate(): Promise<void> {
  await enqueueLifecycle(stopClientInternal);
}
