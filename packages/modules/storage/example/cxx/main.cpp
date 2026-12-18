#include <nv/storage/StorageHybridSpec.generated.hpp>

#include <cstdint>
#include <cstdlib>
#include <filesystem>
#include <iostream>
#include <optional>
#include <span>
#include <sstream>
#include <stdexcept>
#include <string>
#include <string_view>
#include <vector>

namespace {

using nv::hybrid::BatchError;
using nv::hybrid::DirectError;
using nv::hybrid::StorageBatch;
using nv::hybrid::StorageClient;

std::vector<uint8_t> to_bytes(std::string_view text) {
  return std::vector<uint8_t>(
      reinterpret_cast<const uint8_t*>(text.data()),
      reinterpret_cast<const uint8_t*>(text.data()) + text.size());
}

std::string to_string(std::span<const uint8_t> bytes) {
  return std::string(reinterpret_cast<const char*>(bytes.data()), bytes.size());
}

void require(bool condition, std::string_view message) {
  if (!condition) {
    throw std::runtime_error(std::string("assertion failed: ") + std::string(message));
  }
}

void set_env_var(const char* name, const std::string& value) {
#if defined(_WIN32)
  require(_putenv_s(name, value.c_str()) == 0, std::string("failed to set env var ") + name);
#else
  require(setenv(name, value.c_str(), 1) == 0, std::string("failed to set env var ") + name);
#endif
}

void clear_env_var(const char* name) {
#if defined(_WIN32)
  require(_putenv_s(name, "") == 0, std::string("failed to clear env var ") + name);
#else
  require(unsetenv(name) == 0, std::string("failed to clear env var ") + name);
#endif
}

void configure_storage_env(const std::optional<std::filesystem::path>& data_dir, bool clean_existing) {
  if (data_dir.has_value()) {
    if (clean_existing) {
      std::error_code ec;
      std::filesystem::remove_all(*data_dir, ec);
      require(!ec, "failed to clear pre-existing WAL directory: " + ec.message());
    }
    std::filesystem::create_directories(*data_dir);
    set_env_var("NV_STORAGE_DATA_DIR", data_dir->string());
  } else {
    clear_env_var("NV_STORAGE_DATA_DIR");
  }
}

int run_self_test(const std::optional<std::filesystem::path>& data_dir) {
  configure_storage_env(data_dir, /*clean_existing=*/true);
  if (!data_dir.has_value()) {
    const char* env_val = std::getenv("NV_STORAGE_DATA_DIR");
    require(env_val == nullptr || env_val[0] == '\0',
            "NV_STORAGE_DATA_DIR must be cleared in in-memory mode");
  }

  // 1. Direct single-op CRUD + binary embedded-NUL payload + delete idempotence.
  {
    auto client = StorageClient::direct();

    const auto theme_key = to_bytes("theme_pref");
    const auto theme_val = to_bytes("dark-high-contrast");
    require(client.put("showcase", theme_key, theme_val).has_value(), "UTF-8 put succeeds");

    const auto read_theme = client.get("showcase", theme_key).value();
    require(read_theme.has_value() && *read_theme == theme_val, "UTF-8 put/get round-trip");

    const auto bin_key = to_bytes("binary_counter");
    const std::vector<uint8_t> bin_val = {0x00, 0x01, 0x7F, 0x80, 0xFE, 0xFF, 0x2A};
    require(client.put("showcase", bin_key, bin_val).has_value(), "binary put succeeds");

    const auto read_bin = client.get("showcase", bin_key).value();
    require(read_bin.has_value() && *read_bin == bin_val, "binary payload with 0x00 round-trip");

    const auto temp_key = to_bytes("ephemeral");
    require(client.put("showcase", temp_key, to_bytes("delete-me")).has_value(), "ephemeral put");
    require(client.delete_("showcase", temp_key).value(), "delete existing key returns true");
    require(!client.delete_("showcase", temp_key).value(), "delete missing key returns false");
    require(!client.get("showcase", temp_key).value().has_value(), "deleted key reads back as nullopt");

    // 2. Coalesced multi-op StorageBatch with interleaved read-your-own-writes.
    StorageBatch batch;
    const auto alpha_key = to_bytes("alpha");
    const auto alpha_val = to_bytes("first-value");
    const auto beta_key = to_bytes("beta");
    const auto beta_val = to_bytes("second-value");

    batch.put("batch_ns", alpha_key, alpha_val);
    batch.put("batch_ns", beta_key, beta_val);
    const auto tok_get1 = batch.get("batch_ns", alpha_key);
    const auto tok_del1 = batch.delete_("batch_ns", alpha_key);
    const auto tok_get2 = batch.get("batch_ns", alpha_key);
    const auto tok_del2 = batch.delete_("batch_ns", alpha_key);

    const auto replies = client.submit_batch(batch);
    const auto got1 = replies.read(tok_get1);
    const bool del1 = replies.read(tok_del1);
    const auto got2 = replies.read(tok_get2);
    const bool del2 = replies.read(tok_del2);

    require(got1.has_value() && *got1 == alpha_val, "batch read-your-own-writes");
    require(del1, "batch first delete returns true");
    require(!got2.has_value(), "batch get after delete returns nullopt");
    require(!del2, "batch second delete returns false");

    // 3. Mid-batch validation error reports exact op_index == 1 and NV_MOD_INVALID_ARG.
    StorageBatch bad_batch;
    bad_batch.put("batch_ns", to_bytes("valid_before_err"), to_bytes("ok"));
    bad_batch.put("batch_ns", std::span<const uint8_t>{}, to_bytes("empty-key"));

    bool caught_bad_batch = false;
    try {
      (void)client.submit_batch(bad_batch);
    } catch (const BatchError& err) {
      caught_bad_batch = (err.code() == NV_MOD_INVALID_ARG && err.op_index() == 1u);
    }
    require(caught_bad_batch, "mid-batch empty key must fail with NV_MOD_INVALID_ARG at op 1");
  }

  // 4. When backed by an on-disk WAL directory, reopen a fresh client and verify durability.
  if (data_dir.has_value()) {
    {
      auto reopened = StorageClient::direct();
      const auto theme = reopened.get("showcase", to_bytes("theme_pref")).value();
      require(theme.has_value() && to_string(*theme) == "dark-high-contrast",
              "WAL durability across StorageClient reopen (theme_pref)");

      const auto beta = reopened.get("batch_ns", to_bytes("beta")).value();
      require(beta.has_value() && to_string(*beta) == "second-value",
              "WAL durability across StorageClient reopen (batch_ns/beta)");

      const auto deleted_alpha = reopened.get("batch_ns", to_bytes("alpha")).value();
      require(!deleted_alpha.has_value(),
              "WAL tombstone durability across StorageClient reopen (batch_ns/alpha)");
    }

    std::error_code ec;
    std::filesystem::remove_all(*data_dir, ec);
    require(!ec, "failed to remove WAL test directory after closing client: " + ec.message());
  }

  std::cout << "storage_cxx_showcase self-test passed"
            << (data_dir.has_value() ? " (WAL on-disk + reopen)\n" : " (in-memory)\n");
  return 0;
}

int run_interactive(const std::optional<std::filesystem::path>& data_dir) {
  configure_storage_env(data_dir, /*clean_existing=*/false);
  auto client = StorageClient::direct();
  std::cout << "NativeView Storage C++20 Host Showcase\n"
            << "Mode: " << (data_dir.has_value() ? data_dir->string() : "in-memory") << "\n"
            << "Commands: put <ns> <key> <value> | get <ns> <key> | del <ns> <key> | demo | quit\n";

  std::string line;
  while (std::cout << "> " && std::getline(std::cin, line)) {
    std::istringstream iss(line);
    std::string cmd;
    if (!(iss >> cmd)) {
      continue;
    }
    try {
      if (cmd == "quit" || cmd == "exit") {
        break;
      } else if (cmd == "put") {
        std::string ns, key, val;
        if (!(iss >> ns >> key)) {
          std::cout << "usage: put <ns> <key> <value>\n";
          continue;
        }
        std::getline(iss >> std::ws, val);
        const auto put_res = client.put(ns, to_bytes(key), to_bytes(val));
        if (!put_res) throw put_res.error();
        std::cout << "ok\n";
      } else if (cmd == "get") {
        std::string ns, key;
        if (!(iss >> ns >> key)) {
          std::cout << "usage: get <ns> <key>\n";
          continue;
        }
        const auto res = client.get(ns, to_bytes(key));
        if (!res) throw res.error();
        if (res->has_value()) {
          std::cout << to_string(**res) << "\n";
        } else {
          std::cout << "<not found>\n";
        }
      } else if (cmd == "del") {
        std::string ns, key;
        if (!(iss >> ns >> key)) {
          std::cout << "usage: del <ns> <key>\n";
          continue;
        }
        const auto res = client.delete_(ns, to_bytes(key));
        if (!res) throw res.error();
        std::cout << (*res ? "deleted\n" : "absent\n");
      } else if (cmd == "demo") {
        StorageBatch batch;
        batch.put("demo", to_bytes("greeting"), to_bytes("hello from C++20 StorageBatch"));
        const auto tok = batch.get("demo", to_bytes("greeting"));
        const auto replies = client.submit_batch(batch);
        const auto val = replies.read(tok);
        std::cout << "batch reply: " << (val.has_value() ? to_string(*val) : "<none>") << "\n";
      } else {
        std::cout << "unknown command: " << cmd << "\n";
      }
    } catch (const BatchError& err) {
      std::cout << "BatchError(code=" << err.code() << "): " << err.what() << "\n";
    } catch (const DirectError& err) {
      std::cout << "DirectError(code=" << err.code() << "): " << err.what() << "\n";
    }
  }
  return 0;
}

}  // namespace

int main(int argc, char** argv) {
  bool self_test = false;
  std::optional<std::filesystem::path> data_dir;

  for (int i = 1; i < argc; ++i) {
    const std::string_view arg(argv[i]);
    if (arg == "--self-test") {
      self_test = true;
    } else if (arg == "--data-dir" && i + 1 < argc) {
      data_dir = std::filesystem::path(argv[++i]);
    } else if (arg == "--help" || arg == "-h") {
      std::cout << "Usage: storage_cxx_showcase [--self-test] [--data-dir <path>]\n";
      return 0;
    } else {
      std::cerr << "Unknown argument: " << arg << "\n";
      return 2;
    }
  }

  try {
    return self_test ? run_self_test(data_dir) : run_interactive(data_dir);
  } catch (const std::exception& err) {
    std::cerr << "Error: " << err.what() << "\n";
    return 1;
  }
}
