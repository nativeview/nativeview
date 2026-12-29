-- NativeView LSP setup for Neovim 0.11+ (`vim.lsp.config` / `vim.lsp.enable`)
-- and Neovim 0.10 (`vim.lsp.start` FileType autocmd fallback).

local M = {}

local SERVER_NAME = "nativeview"
local AUGROUP_NAME = "NativeViewLsp"
local DEFAULT_ROOT_MARKERS = { "nativeview.toml", "Cargo.toml", ".git" }

local state = {
  opts = {
    autostart = true,
    cmd = nil,
    filetypes = { "rust" },
    root_markers = DEFAULT_ROOT_MARKERS,
  },
  last_resolved_by_root = {},
  commands_registered = false,
  configured = false,
}

local function binary_name(base)
  if vim.fn.has("win32") == 1 and not base:lower():match("%.exe$") then
    return base .. ".exe"
  end
  return base
end

local function is_executable(path)
  return type(path) == "string" and #path > 0 and vim.fn.executable(path) == 1
end

local function find_root(bufnr, markers)
  local name = vim.api.nvim_buf_get_name(bufnr or 0)
  local start_dir = (#name > 0) and vim.fs.dirname(name) or vim.fn.getcwd()
  if vim.fs and vim.fs.root then
    return vim.fs.root(start_dir, markers)
  end
  local found = vim.fs.find(markers, { upward = true, path = start_dir })[1]
  return found and vim.fs.dirname(found) or start_dir
end

--- Resolves the `nativeview-lsp` command vector for a specific workspace root:
--- 1. `opts.cmd` (table or string)
--- 2. Project `target/release/nativeview-lsp` or `target/debug/nativeview-lsp`
--- 3. `nativeview-lsp` on `PATH`
function M.resolve_cmd_for_root(opts, root)
  opts = opts or state.opts
  if type(opts.cmd) == "table" and #opts.cmd > 0 then
    return opts.cmd
  end
  if type(opts.cmd) == "string" and #opts.cmd > 0 then
    return { opts.cmd }
  end

  local lsp_bin = binary_name("nativeview-lsp")
  if type(root) == "string" and #root > 0 then
    for _, profile in ipairs({ "release", "debug" }) do
      local candidate = root .. "/target/" .. profile .. "/" .. lsp_bin
      if is_executable(candidate) then
        return { candidate }
      end
    end
  end

  if is_executable("nativeview-lsp") then
    return { "nativeview-lsp" }
  end

  return nil
end

--- Resolves the `nativeview-lsp` command vector for a buffer (defaults to current buffer).
function M.resolve_cmd(opts, bufnr)
  opts = opts or state.opts
  local root = find_root(bufnr, opts.root_markers or DEFAULT_ROOT_MARKERS)
  return M.resolve_cmd_for_root(opts, root)
end

--- Returns a Neovim 0.11+ `cmd(dispatchers, config)` function that resolves
--- workspace-local `target/` binaries dynamically per buffer/workspace root.
function M.make_cmd(opts)
  return function(dispatchers, config)
    local effective_opts = opts or state.opts
    local root_dir = config and config.root_dir or find_root(0, effective_opts.root_markers or DEFAULT_ROOT_MARKERS)
    local resolved = M.resolve_cmd_for_root(effective_opts, root_dir)
    if not resolved then
      vim.schedule(function()
        vim.notify(
          "nativeview-lsp not found. Install `nativeview-lsp` or configure `cmd`.",
          vim.log.levels.WARN
        )
      end)
      return {
        request = function()
          return false
        end,
        notify = function()
          return false
        end,
        is_closing = function()
          return true
        end,
        terminate = function() end,
      }
    end
    state.last_resolved_by_root[root_dir or ""] = resolved
    return vim.lsp.rpc.start(resolved, dispatchers, {
      cwd = config and (config.cmd_cwd or config.root_dir) or nil,
      env = config and config.cmd_env or nil,
    })
  end
end

local function get_active_clients()
  if vim.lsp.get_clients then
    return vim.lsp.get_clients({ name = SERVER_NAME })
  end
  return {}
end

local function format_client_cmd(client)
  local cfg_cmd = client.config and client.config.cmd or nil
  if type(cfg_cmd) == "table" then
    return table.concat(cfg_cmd, " ")
  end
  local cached = state.last_resolved_by_root[client.root_dir or ""]
  if type(cached) == "table" then
    return table.concat(cached, " ")
  end
  local resolved = M.resolve_cmd_for_root(state.opts, client.root_dir)
  if type(resolved) == "table" then
    return table.concat(resolved, " ")
  end
  return "nativeview-lsp"
end

local function start_fallback_for_buf(bufnr)
  local root_dir = find_root(bufnr, state.opts.root_markers)
  local cmd = M.resolve_cmd_for_root(state.opts, root_dir)
  if not cmd then
    vim.notify(
      "nativeview-lsp not found. Install `nativeview-lsp` or pass `cmd` to require('nativeview').setup().",
      vim.log.levels.WARN
    )
    return
  end
  state.last_resolved_by_root[root_dir or ""] = cmd
  vim.lsp.start({
    name = SERVER_NAME,
    cmd = cmd,
    root_dir = root_dir,
  }, { bufnr = bufnr })
end

function M.info()
  local clients = get_active_clients()
  if #clients == 0 then
    local resolved = M.resolve_cmd(state.opts, 0)
    local hint = resolved and table.concat(resolved, " ") or "not found"
    vim.notify("NativeView LSP: not attached (resolved cmd: " .. hint .. ")", vim.log.levels.INFO)
    return
  end
  local lines = { "NativeView LSP clients:" }
  for _, c in ipairs(clients) do
    table.insert(
      lines,
      string.format("  id=%d root=%s cmd=%s", c.id, c.root_dir or "-", format_client_cmd(c))
    )
  end
  vim.notify(table.concat(lines, "\n"), vim.log.levels.INFO)
end

function M.restart()
  local clients = get_active_clients()
  for _, c in ipairs(clients) do
    c:stop(true)
  end
  vim.defer_fn(function()
    if vim.lsp.enable then
      -- Preserve any user `vim.lsp.config("nativeview", ...)` overrides instead of clobbering them.
      vim.lsp.enable(SERVER_NAME, false)
      vim.lsp.enable(SERVER_NAME, true)
    else
      local bufnr = vim.api.nvim_get_current_buf()
      if vim.tbl_contains(state.opts.filetypes, vim.bo[bufnr].filetype) then
        start_fallback_for_buf(bufnr)
      end
    end
  end, 150)
end

function M.register_commands()
  if state.commands_registered then
    return
  end
  state.commands_registered = true
  vim.api.nvim_create_user_command("NativeViewLspInfo", function()
    M.info()
  end, { desc = "Show active NativeView LSP client details" })
  vim.api.nvim_create_user_command("NativeViewLspRestart", function()
    M.restart()
  end, { desc = "Restart the NativeView language server" })
end

function M.setup(opts)
  opts = opts or {}
  state.opts = vim.tbl_deep_extend("force", state.opts, opts)
  state.configured = true
  M.register_commands()

  if not state.opts.autostart then
    return
  end

  if vim.lsp.config and vim.lsp.enable then
    local cfg = {}
    if opts.cmd ~= nil then
      if type(opts.cmd) == "string" then
        cfg.cmd = { opts.cmd }
      else
        cfg.cmd = opts.cmd
      end
    end
    if opts.filetypes ~= nil then
      cfg.filetypes = opts.filetypes
    end
    if opts.root_markers ~= nil then
      cfg.root_markers = opts.root_markers
    end
    if next(cfg) ~= nil then
      vim.lsp.config(SERVER_NAME, cfg)
    end
    vim.lsp.enable(SERVER_NAME)
    return
  end

  local group = vim.api.nvim_create_augroup(AUGROUP_NAME, { clear = true })
  vim.api.nvim_create_autocmd("FileType", {
    group = group,
    pattern = state.opts.filetypes,
    callback = function(args)
      start_fallback_for_buf(args.buf)
    end,
  })
end

return M
