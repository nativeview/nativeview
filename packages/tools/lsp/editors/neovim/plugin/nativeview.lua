if vim.g.loaded_nativeview == 1 then
  return
end
vim.g.loaded_nativeview = 1

local nativeview = require("nativeview")
nativeview.register_commands()

if vim.g.nativeview_lsp_autostart == true then
  nativeview.setup()
end
