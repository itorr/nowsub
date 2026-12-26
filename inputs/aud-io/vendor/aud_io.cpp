#define WIN32_LEAN_AND_MEAN
#define NOMINMAX
#include "aud_io.h"
#include <windows.h>
#include <algorithm>
#include <array>
#include <atomic>
#include <bcrypt.h>
#include <cmath>
#include <cstring>
#include <filesystem>
#include <memory>
#include <mutex>
#include <optional>
#include <sddl.h>
#include <shlobj.h>
#include <stdexcept>
#include <string>
#include <thread>
#include <vector>

namespace impl {
namespace fs = std::filesystem;
constexpr uint64_t magic = 0x314f494455414d53ull;
constexpr uint32_t capacity = 16384, max_frames = 8192;
// A resource bound, not a channel/rate whitelist. Reserve address space and
// commit only the pages required by the active format; grow on format changes.
constexpr uint32_t payload_bytes = 32 * 1024 * 1024;
#if !defined(_M_IX86) && !defined(_M_X64)
#error aud-io requires Windows x86 or x64
#endif
static_assert(std::atomic_ref<uint64_t>::is_always_lock_free);
thread_local std::string error;
struct Handle {
    HANDLE h = nullptr;
    Handle() = default;
    explicit Handle(HANDLE v) : h(v == INVALID_HANDLE_VALUE ? nullptr : v) {}
    ~Handle() {
        if (h)
            CloseHandle(h);
    }
    Handle(const Handle &) = delete;
    Handle &operator=(const Handle &) = delete;
    Handle(Handle &&o) noexcept : h(o.h) { o.h = nullptr; }
    Handle &operator=(Handle &&o) noexcept {
        if (this != &o) {
            if (h)
                CloseHandle(h);
            h = o.h;
            o.h = nullptr;
        }
        return *this;
    }
};
void require(bool ok, const char *message) {
    if (!ok)
        throw std::runtime_error(message);
}
template <class F> int control(F &&f) noexcept {
    try {
        f();
        error.clear();
        return AUD_IO_OK;
    } catch (const std::exception &e) {
        try {
            error = e.what();
        } catch (...) {
        }
        return AUD_IO_SYSTEM;
    } catch (...) {
        return AUD_IO_SYSTEM;
    }
}
uint32_t sample_bytes(uint32_t t) noexcept {
    switch (t) {
    case AUD_IO_S16:
        return 2;
    case AUD_IO_S24:
        return 3;
    case AUD_IO_S32:
    case AUD_IO_F32:
        return 4;
    case AUD_IO_F64:
    case AUD_IO_S64:
        return 8;
    case AUD_IO_S8:
    case AUD_IO_U8:
        return 1;
    default:
        return 0;
    }
}
bool valid(aud_io_format f) noexcept {
    uint32_t bits = sample_bytes(f.sample_type) * 8;
    bool integer = f.sample_type != AUD_IO_F32 && f.sample_type != AUD_IO_F64;
    return f.sample_rate > 0 && f.channels > 0 && bits &&
           uint64_t(f.channels) * (bits / 8) <= payload_bytes / 2 &&
           (f.valid_bits == 0 ||
            (f.valid_bits <= bits && f.valid_bits >= 1 && (integer || f.valid_bits == bits)));
}
bool same_format(aud_io_format a, aud_io_format b) noexcept {
    return std::memcmp(&a, &b, sizeof(a)) == 0;
}
uint32_t frame_bytes(aud_io_format f) noexcept { return f.channels * sample_bytes(f.sample_type); }
struct Layout {
    uint32_t bytes, words, frames;
};
Layout layout(aud_io_format f) noexcept {
    uint32_t bytes = frame_bytes(f), words = (bytes + 7) / 8;
    return {bytes, words, std::min(capacity, payload_bytes / (words * 8))};
}
// Keep this equivalent to ^[A-Za-z0-9][A-Za-z0-9_-]{0,63}$ in every binding.
bool valid_name(const char *name) noexcept {
    if (!name || !*name)
        return false;
    size_t n = 0;
    for (; name[n]; ++n) {
        unsigned char c = static_cast<unsigned char>(name[n]);
        bool alnum = (c >= 'A' && c <= 'Z') || (c >= 'a' && c <= 'z') || (c >= '0' && c <= '9');
        if (n >= 64 || !(alnum || (n > 0 && (c == '_' || c == '-'))))
            return false;
    }
    return true;
}
// NTFS is normally case insensitive. Encode bytes for discovery file names so
// Music and music remain different sources without introducing another ID.
std::string file_name(const char *name) {
    const char *hex = "0123456789abcdef";
    std::string out;
    for (const unsigned char *p = reinterpret_cast<const unsigned char *>(name); *p; ++p) {
        out += hex[*p >> 4];
        out += hex[*p & 15];
    }
    return out;
}
uint64_t birth(HANDLE process) {
    FILETIME c{}, e{}, k{}, u{};
    require(GetProcessTimes(process, &c, &e, &k, &u) != 0, "Cannot query source process identity");
    return (uint64_t(c.dwHighDateTime) << 32) | c.dwLowDateTime;
}
uint64_t random_id() {
    uint64_t value = 0;
    require(BCryptGenRandom(nullptr, reinterpret_cast<PUCHAR>(&value), sizeof(value),
                            BCRYPT_USE_SYSTEM_PREFERRED_RNG) == 0,
            "Random identity failed");
    return value ? value : 1;
}
DWORD session() {
    DWORD id = 0;
    require(ProcessIdToSessionId(GetCurrentProcessId(), &id) != 0, "Cannot query login session");
    return id;
}
constexpr DWORD discovery_recheck_ms = 1000;
fs::path directory() {
    PWSTR p = nullptr;
    require(SUCCEEDED(SHGetKnownFolderPath(FOLDERID_LocalAppData, 0, nullptr, &p)),
            "LocalAppData unavailable");
    fs::path root(p);
    CoTaskMemFree(p);
    root /= L"aud-io";
    root /= L"sources";
    root /= std::to_wstring(session());
    fs::create_directories(root);
    return root;
}
// Full-trust packaged publishers can have a private copy of LocalAppData.
// Only inspect the Aud-IO registry for this Windows user and logon session.
std::vector<fs::path> registry_directories(const fs::path &root) {
    static std::mutex mutex;
    static fs::path cached_root;
    static std::vector<fs::path> directories;
    static ULONGLONG checked_at = 0;
    std::lock_guard lock(mutex);
    const auto now = GetTickCount64();
    if (cached_root != root || now - checked_at >= discovery_recheck_ms) {
        const auto local = root.parent_path().parent_path().parent_path();
        const auto relative = root.lexically_relative(local);
        std::vector<fs::path> next{root};
        std::error_code error;
        for (fs::directory_iterator package(local / L"Packages", error), end;
             !error && package != end; package.increment(error)) {
            auto candidate = package->path() / L"LocalCache" / L"Local" / relative;
            std::error_code status;
            if (fs::is_directory(candidate, status))
                next.push_back(std::move(candidate));
        }
        directories = std::move(next);
        cached_root = root;
        checked_at = now;
    }
    return directories;
}
struct Security {
    PSECURITY_DESCRIPTOR descriptor = nullptr;
    SECURITY_ATTRIBUTES attributes{};
    Security() {
        HANDLE raw = nullptr;
        require(OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &raw) != 0, "Cannot query user");
        Handle token(raw);
        DWORD size = 0;
        GetTokenInformation(token.h, TokenUser, nullptr, 0, &size);
        std::vector<uint8_t> data(size);
        require(GetTokenInformation(token.h, TokenUser, data.data(), size, &size) != 0,
                "Cannot query user SID");
        LPWSTR sid = nullptr;
        require(ConvertSidToStringSidW(reinterpret_cast<TOKEN_USER *>(data.data())->User.Sid,
                                       &sid) != 0,
                "Cannot format SID");
        std::wstring sddl = L"D:P(A;;GA;;;";
        sddl += sid;
        sddl += L")";
        LocalFree(sid);
        require(ConvertStringSecurityDescriptorToSecurityDescriptorW(sddl.c_str(), SDDL_REVISION_1,
                                                                     &descriptor, nullptr) != 0,
                "Cannot create shared memory permissions");
        attributes = {sizeof(attributes), descriptor, FALSE};
    }
    ~Security() {
        if (descriptor)
            LocalFree(descriptor);
    }
};
/* Wire v1: explicit fixed width/alignment, no std::atomic objects or pointers.
   All concurrent access goes through lock-free atomic_ref. MSVC on x86/x64
   implements SC loads with reads only; receivers map FILE_MAP_READ. */
struct alignas(64) Header {
    uint64_t signature = magic, bytes = 0;
    uint32_t protocol = 1, frames = capacity;
    char name[65]{};
    uint8_t name_padding[39]{};
    alignas(64) uint64_t generation = 0;
    uint64_t format_words[2]{}, process_birth = 0, pid = 0;
    uint8_t head_padding[24]{};
    alignas(64) uint64_t head = 0;
    uint8_t alive_padding[56]{};
    alignas(64) uint64_t alive = 1;
    uint8_t end_padding[56]{};
};
static_assert(sizeof(Header) == 320);
static_assert(offsetof(Header, head) % 64 == 0 && offsetof(Header, alive) % 64 == 0);
struct Wire {
    Header header;
    uint64_t sequences[capacity];
    uint64_t payload[payload_bytes / 8];
};
struct Descriptor {
    uint64_t signature = magic;
    uint32_t protocol = 1, bytes = sizeof(Descriptor), pid = 0, reserved = 0;
    uint64_t process_birth = 0;
    aud_io_source source{};
};
static_assert(sizeof(aud_io_format) == 16);
static_assert(sizeof(aud_io_source) == 96 && offsetof(aud_io_source, generation) == 88);
static_assert(sizeof(aud_io_read_result) == 32 && offsetof(aud_io_read_result, generation) == 24);
static_assert(sizeof(Descriptor) == 128 && offsetof(Descriptor, source) == 32);
static_assert(offsetof(Wire, sequences) == 320 && offsetof(Wire, payload) == 131392);
static_assert(offsetof(Header, generation) == 128 && offsetof(Header, head) == 192 &&
              offsetof(Header, alive) == 256);
uint64_t load(const uint64_t &x) noexcept {
    return std::atomic_ref<uint64_t>(const_cast<uint64_t &>(x)).load(std::memory_order_seq_cst);
}
void store(uint64_t &x, uint64_t v) noexcept {
    std::atomic_ref<uint64_t>(x).store(v, std::memory_order_seq_cst);
}
std::wstring mapping_name(const Descriptor &d) {
    std::string name(d.source.name);
    return std::wstring(name.begin(), name.end());
}
bool snapshot(const Header &h, aud_io_format &format, uint64_t &generation) noexcept {
    generation = load(h.generation);
    if (!generation)
        return false;
    std::array<uint64_t, 2> words{load(h.format_words[0]), load(h.format_words[1])};
    std::memcpy(&format, words.data(), sizeof(format));
    return load(h.generation) == generation && load(h.alive) == 1 && valid(format);
}
void configure(Header &h, const Descriptor &d, uint64_t position = 0) noexcept {
    // Zero means a transition. Readers validate generation AFTER copying too.
    // Never memset/reconstruct an existing mapping while readers can access it.
    store(h.generation, 0);
    store(h.alive, 0);
    std::array<uint64_t, 2> words{};
    std::memcpy(words.data(), &d.source.format, sizeof(d.source.format));
    store(h.format_words[0], words[0]);
    store(h.format_words[1], words[1]);
    store(h.process_birth, d.process_birth);
    store(h.pid, d.pid);
    store(h.head, position);
    store(h.alive, 1);
    store(h.generation, d.source.generation);
}
struct Mapping {
    Handle handle;
    Wire *wire = nullptr;
    uint64_t initial_head = 0, initial_generation = 0;
    aud_io_format prepared{};
    std::vector<uint8_t> scratch_a, scratch_b;
    ~Mapping() {
        if (wire)
            UnmapViewOfFile(wire);
    }
    void commit(aud_io_format f) {
        auto l = layout(f);
        size_t used = offsetof(Wire, payload) + size_t(l.frames) * l.words * 8;
        require(VirtualAlloc(wire, used, MEM_COMMIT, PAGE_READWRITE) != nullptr,
                "Insufficient memory for this audio format");
        // Pre-touch committed pages without changing shared PCM or sequence data.
        for (size_t offset = offsetof(Wire, sequences); offset < used; offset += 4096) {
            auto &word = *reinterpret_cast<uint64_t *>(reinterpret_cast<uint8_t *>(wire) + offset);
            store(word, load(word));
        }
    }
    static std::unique_ptr<Mapping> create(Descriptor &d) {
        auto name = mapping_name(d);
        Security security;
        auto m = std::make_unique<Mapping>();
        m->handle =
            Handle(CreateFileMappingW(INVALID_HANDLE_VALUE, &security.attributes,
                                      PAGE_READWRITE | SEC_RESERVE, 0, sizeof(Wire), name.c_str()));
        bool exists = GetLastError() == ERROR_ALREADY_EXISTS;
        require(m->handle.h != nullptr, "Cannot create shared memory");
        m->wire = static_cast<Wire *>(
            MapViewOfFile(m->handle.h, FILE_MAP_ALL_ACCESS, 0, 0, sizeof(Wire)));
        require(m->wire != nullptr, "Cannot map sender memory");
        m->commit(d.source.format);
        if (!exists) {
            // Touch pages before audio starts, before publishing discovery.
            Header h{};
            h.bytes = sizeof(Wire);
            std::memcpy(h.name, d.source.name, sizeof(h.name));
            std::memcpy(&m->wire->header, &h, sizeof(h));
        } else {
            const auto &h = m->wire->header;
            require(h.signature == magic && h.protocol == 1 && h.bytes == sizeof(Wire) &&
                        h.frames == capacity && std::memcmp(h.name, d.source.name, 65) == 0,
                    "System object name is used by another protocol");
        }
        configure(m->wire->header, d);
        return m;
    }
    static std::unique_ptr<Mapping> open(const Descriptor &d, bool prepare = false,
                                         Descriptor *discovered = nullptr) {
        Handle handle(OpenFileMappingW(FILE_MAP_READ, FALSE, mapping_name(d).c_str()));
        if (discovered && !handle.h)
            return nullptr; // Normal for leftover files from terminated publishers.
        require(handle.h != nullptr, "Source memory unavailable");
        auto m = std::make_unique<Mapping>();
        m->handle = std::move(handle);
        m->wire =
            static_cast<Wire *>(MapViewOfFile(m->handle.h, FILE_MAP_READ, 0, 0, sizeof(Wire)));
        require(m->wire != nullptr, "Cannot map receiver memory");
        MEMORY_BASIC_INFORMATION region{};
        require(VirtualQuery(m->wire, &region, sizeof(region)) && region.State == MEM_COMMIT &&
                    region.RegionSize >= sizeof(Header) && !(region.Protect & (PAGE_NOACCESS | PAGE_GUARD)),
                "Source header unavailable");
        const auto &h = m->wire->header;
        aud_io_format format{};
        uint64_t generation = 0;
        require(h.signature == magic && h.protocol == 1 && h.bytes == sizeof(Wire) &&
                    h.frames == capacity && snapshot(h, format, generation) &&
                    std::memcmp(h.name, d.source.name, 65) == 0,
                "Incompatible source memory");
        const auto pid = load(h.pid), created = load(h.process_birth);
        require(pid && pid <= UINT32_MAX && created && load(h.generation) == generation &&
                    load(h.alive) == 1, "Source changed during discovery");
        if (discovered) {
            // A package overlay can mask the current registration with an older
            // file of the same name. Only the live mapping identifies its owner.
            discovered->pid = static_cast<uint32_t>(pid);
            discovered->process_birth = created;
        } else {
            require(pid == d.pid && created == d.process_birth, "Source owner changed");
        }
        m->initial_head = load(h.head);
        m->initial_generation = generation;
        m->prepared = format;
        if (prepare) {
            m->scratch_a.resize(frame_bytes(format));
            m->scratch_b.resize(frame_bytes(format));
        }
        return m;
    }
};
Handle process(const Descriptor &d) {
    Handle p(OpenProcess(SYNCHRONIZE | PROCESS_QUERY_LIMITED_INFORMATION, FALSE, d.pid));
    require(p.h && WaitForSingleObject(p.h, 0) == WAIT_TIMEOUT && birth(p.h) == d.process_birth,
            "Source process is offline");
    return p;
}
bool read_descriptor(const fs::path &path, Descriptor &d) {
    Handle f(CreateFileW(path.c_str(), GENERIC_READ,
                         FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE, nullptr,
                         OPEN_EXISTING, 0, nullptr));
    if (!f.h)
        return false;
    LARGE_INTEGER size{};
    DWORD n = 0;
    if (!GetFileSizeEx(f.h, &size) || size.QuadPart != sizeof(d) ||
        !ReadFile(f.h, &d, sizeof(d), &n, nullptr) || n != sizeof(d))
        return false;
    if (d.signature != magic || d.protocol != 1 || d.bytes != sizeof(d) ||
        !valid(d.source.format) || !std::memchr(d.source.name, 0, sizeof(d.source.name)) ||
        !valid_name(d.source.name))
        return false;
    const auto filename = file_name(d.source.name) + ".source";
    return path.filename().native() == std::wstring(filename.begin(), filename.end());
}
bool read_live_descriptor(const fs::path &path, Descriptor &d) {
    if (!read_descriptor(path, d))
        return false;
    try {
        auto mapping = Mapping::open(d, false, &d);
        if (!mapping)
            return false;
        auto publisher = process(d);
        d.source.format = mapping->prepared;
        d.source.generation = mapping->initial_generation;
        return true;
    } catch (...) {
        return false;  // The sender may exit or change format during discovery.
    }
}
std::optional<Descriptor> find_source(const fs::path &root, const char *name) {
    const auto filename = file_name(name) + ".source";
    for (const auto &directory : registry_directories(root)) {
        Descriptor descriptor{};
        if (read_live_descriptor(directory / filename, descriptor))
            return descriptor;
    }
    return std::nullopt;
}
struct DiscoveredSource {
    Descriptor descriptor;
    fs::path directory;
};
std::vector<DiscoveredSource> enumerate(const fs::path &root) {
    std::vector<DiscoveredSource> out;
    for (const auto &directory : registry_directories(root)) {
        std::error_code error;
        for (fs::directory_iterator entry(directory, error), end;
             !error && entry != end; entry.increment(error)) {
            if (entry->path().extension() != L".source")
                continue;
            Descriptor descriptor{};
            if (read_live_descriptor(entry->path(), descriptor) &&
                std::none_of(out.begin(), out.end(), [&](const auto &source) {
                    return std::strcmp(source.descriptor.source.name, descriptor.source.name) == 0;
                })) {
                out.push_back({descriptor, directory});
            }
        }
    }
    std::sort(out.begin(), out.end(), [](const auto &a, const auto &b) {
        return std::strcmp(a.descriptor.source.name, b.descriptor.source.name) < 0;
    });
    return out;
}
void publish_record(const fs::path &target, const void *data, DWORD size) {
    auto temp = target;
    temp += "." + std::to_string(random_id()) + ".tmp";
    try {
        {
            Handle f(CreateFileW(temp.c_str(), GENERIC_WRITE, 0, nullptr, CREATE_NEW,
                                 FILE_ATTRIBUTE_NORMAL, nullptr));
            DWORD n = 0;
            require(f.h && WriteFile(f.h, data, size, &n, nullptr) && n == size,
                    "Cannot publish source descriptor");
        }
        // Windows may keep a replaced descriptor delete-pending until an
        // enumerator closes it. Retry only here, never in audio entry points.
        bool committed = false;
        DWORD status = 0;
        for (int retry = 0; retry < 40; ++retry) {
            if (MoveFileExW(temp.c_str(), target.c_str(),
                            MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH)) {
                committed = true;
                break;
            }
            status = GetLastError();
            if (status != ERROR_ACCESS_DENIED && status != ERROR_SHARING_VIOLATION)
                break;
            Sleep(1);
        }
        if (!committed)
            throw std::runtime_error("Cannot commit source descriptor (Windows error " +
                                     std::to_string(status) + ")");
    } catch (...) {
        DeleteFileW(temp.c_str());
        throw;
    }
}
void publish(const fs::path &root, const Descriptor &d) {
    publish_record(root / (file_name(d.source.name) + ".source"), &d, sizeof(d));
}
// Keep optional display metadata separate so v0.2.0 listeners can still open
// every source. A restarted process cannot inherit a stale alias.
struct AliasRecord {
    uint64_t process_birth;
    uint32_t pid;
    char alias[AUD_IO_ALIAS_CAPACITY];
};
static_assert(offsetof(AliasRecord, alias) == 12);
fs::path alias_path(const fs::path &root, const Descriptor &d) {
    return root / (file_name(d.source.name) + ".alias");
}
bool valid_alias(const char *alias) {
    return MultiByteToWideChar(CP_UTF8, MB_ERR_INVALID_CHARS, alias, -1, nullptr, 0) > 0;
}
// A process-specific path cannot be shadowed by a previous publisher's alias.
// Keep the original path for existing clients. Only control operations write it.
fs::path session_alias_path(const fs::path &root, const Descriptor &d) {
    return root / (file_name(d.source.name) + "." + std::to_string(d.process_birth) +
                   "." + std::to_string(d.pid) + ".alias");
}
void publish_alias(const fs::path &root, const Descriptor &d, const char *alias) {
    AliasRecord record{};
    record.process_birth = d.process_birth;
    record.pid = d.pid;
    std::memcpy(record.alias, alias, std::strlen(alias) + 1);
    constexpr DWORD bytes = offsetof(AliasRecord, alias) + sizeof(record.alias);
    publish_record(alias_path(root, d), &record, bytes);
    const auto path = session_alias_path(root, d);
    if (!*alias) {
        DeleteFileW(path.c_str());
    } else {
        try {
            publish_record(path, &record, bytes);
        } catch (...) {
            DeleteFileW(path.c_str()); // Never retain the previous display name.
        }
    }
}
bool read_alias_file(const fs::path &path, const Descriptor &d, aud_io_source_alias &result) {
    Handle f(CreateFileW(path.c_str(), GENERIC_READ,
                         FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE, nullptr,
                         OPEN_EXISTING, 0, nullptr));
    AliasRecord record{};
    LARGE_INTEGER size{};
    DWORD n = 0;
    constexpr DWORD bytes = offsetof(AliasRecord, alias) + sizeof(record.alias);
    if (f.h && GetFileSizeEx(f.h, &size) && size.QuadPart == bytes &&
        ReadFile(f.h, &record, bytes, &n, nullptr) && n == bytes &&
        record.process_birth == d.process_birth && record.pid == d.pid &&
        std::memchr(record.alias, 0, sizeof(record.alias)) && valid_alias(record.alias)) {
        std::memcpy(result.alias, record.alias, std::strlen(record.alias) + 1);
        return true;
    }
    return false;
}
aud_io_source_alias read_alias(const fs::path &root, const DiscoveredSource &source) {
    const auto &d = source.descriptor;
    aud_io_source_alias result{};
    std::memcpy(result.name, d.source.name, sizeof(result.name));
    if (read_alias_file(alias_path(source.directory, d), d, result))
        return result;
    for (const auto &dir : registry_directories(root)) {
        if ((dir != source.directory && read_alias_file(alias_path(dir, d), d, result)) ||
            read_alias_file(session_alias_path(dir, d), d, result))
            break;
    }
    return result;
}
// Reserve display names across processes without registering any receivers.
std::string reserve_name(const fs::path &root, const char *requested, Handle &reservation) {
    require(valid_name(requested), "Name must match ^[A-Za-z0-9][A-Za-z0-9_-]{0,63}$");
    std::string base(requested);
    for (unsigned index = 0; index < 10000; ++index) {
        std::string suffix = index == 0 ? "" : "_" + std::to_string(index);
        size_t length = std::min(base.size(), size_t(64) - suffix.size());
        std::string candidate = base.substr(0, length) + suffix;
        auto path = root / (file_name(candidate.c_str()) + ".lock");
        Handle claim(CreateFileW(path.c_str(), GENERIC_READ | GENERIC_WRITE, 0, nullptr,
                                 OPEN_ALWAYS, FILE_ATTRIBUTE_TEMPORARY | FILE_FLAG_DELETE_ON_CLOSE,
                                 nullptr));
        if (claim.h) {
            reservation = std::move(claim);
            return candidate;
        }
        DWORD status = GetLastError();
        require(status == ERROR_SHARING_VIOLATION || status == ERROR_LOCK_VIOLATION,
                "Cannot reserve source display name");
    }
    throw std::runtime_error("Too many sources with the same display name");
}
struct DirectoryWatch {
    Handle directory_handle, event;
    OVERLAPPED overlapped{};
    std::array<uint8_t, 16384> buffer{};
    bool pending = false;
    explicit DirectoryWatch(const fs::path &root) {
        directory_handle = Handle(
            CreateFileW(root.c_str(), FILE_LIST_DIRECTORY,
                        FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE, nullptr,
                        OPEN_EXISTING, FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OVERLAPPED, nullptr));
        event = Handle(CreateEventW(nullptr, TRUE, FALSE, nullptr));
        require(directory_handle.h && event.h, "Cannot watch source directory");
        arm();
    }
    void arm() {
        ResetEvent(event.h);
        overlapped = {};
        overlapped.hEvent = event.h;
        require(ReadDirectoryChangesW(directory_handle.h, buffer.data(), DWORD(buffer.size()),
                                      FALSE, FILE_NOTIFY_CHANGE_FILE_NAME, nullptr, &overlapped,
                                      nullptr) != 0,
                "Source directory subscription failed");
        pending = true;
    }
    void next() {
        DWORD bytes = 0;
        GetOverlappedResult(directory_handle.h, &overlapped, &bytes, FALSE);
        pending = false;
        arm();
    }
    ~DirectoryWatch() {
        if (pending) {
            CancelIoEx(directory_handle.h, &overlapped);
            DWORD bytes = 0;
            GetOverlappedResult(directory_handle.h, &overlapped, &bytes, TRUE);
        }
    }
};
// Notifications provide the fast path. A missed notification or a transient
// directory error must not leave a running receiver on an old snapshot.
void ensure_directory_watch(std::unique_ptr<DirectoryWatch> &watch, const fs::path &root) {
    if (watch)
        return;
    try {
        watch = std::make_unique<DirectoryWatch>(root);
    } catch (...) {
        // The inventory can still be read while the watch is unavailable.
    }
}
struct Pin {
    std::atomic<Mapping *> &hazard;
    Mapping *value = nullptr;
    Pin(std::atomic<Mapping *> &current, std::atomic<Mapping *> &h) : hazard(h) {
        // One reader per receiver. Publish, then validate before dereferencing;
        // control code can reclaim everything except this one protected view.
        for (int retry = 0; retry < 3; ++retry) {
            auto *p = current.load();
            hazard.store(p);
            if (p == current.load()) {
                value = p;
                return;
            }
            hazard.store(nullptr);
        }
    }
    ~Pin() { hazard.store(nullptr); }
};
bool frame(const Mapping &m, uint64_t index, Layout l, uint8_t *out) noexcept {
    uint32_t slot = uint32_t(index % l.frames);
    const uint64_t &sequence = m.wire->sequences[slot];
    uint64_t expected = index * 2 + 2;
    for (int retry = 0; retry < 2; ++retry) {
        if (load(sequence) != expected)
            continue;
        for (uint32_t word = 0; word < l.words; ++word) {
            uint64_t value = load(m.wire->payload[size_t(slot) * l.words + word]);
            std::memcpy(out + size_t(word) * 8, &value, std::min(8u, l.bytes - word * 8));
        }
        if (load(sequence) == expected)
            return true;
    }
    return false;
}
double decode(const uint8_t *data, uint32_t type) noexcept {
    switch (type) {
    case AUD_IO_S16: {
        int16_t v;
        std::memcpy(&v, data, 2);
        return double(v) / 32768.;
    }
    case AUD_IO_S24: {
        int32_t v =
            int32_t(uint32_t(data[0]) | (uint32_t(data[1]) << 8) | (uint32_t(data[2]) << 16));
        if (v & 0x800000)
            v -= 0x1000000;
        return double(v) / 8388608.;
    }
    case AUD_IO_S32: {
        int32_t v;
        std::memcpy(&v, data, 4);
        return double(v) / 2147483648.;
    }
    case AUD_IO_S8: {
        int8_t v;
        std::memcpy(&v, data, 1);
        return double(v) / 128.;
    }
    case AUD_IO_U8:
        return (double(*data) - 128.) / 128.;
    case AUD_IO_S64: {
        int64_t v;
        std::memcpy(&v, data, 8);
        return double(v) / 9223372036854775808.;
    }
    case AUD_IO_F32: {
        float v;
        std::memcpy(&v, data, 4);
        return std::isfinite(v) ? v : 0.;
    }
    case AUD_IO_F64: {
        double v;
        std::memcpy(&v, data, 8);
        return std::isfinite(v) ? v : 0.;
    }
    default:
        return 0;
    }
}
void encode(uint8_t *data, aud_io_format f, double value) noexcept {
    if (f.sample_type == AUD_IO_F32) {
        float v = float(value);
        std::memcpy(data, &v, 4);
        return;
    }
    if (f.sample_type == AUD_IO_F64) {
        std::memcpy(data, &value, 8);
        return;
    }
    uint32_t bits = sample_bytes(f.sample_type) * 8,
             valid_bits = f.valid_bits ? f.valid_bits : bits;
    double scale = std::ldexp(1., int(valid_bits) - 1);
    int64_t maximum = valid_bits == 64 ? INT64_MAX : int64_t((uint64_t(1) << (valid_bits - 1)) - 1);
    int64_t minimum = valid_bits == 64 ? INT64_MIN : -int64_t(uint64_t(1) << (valid_bits - 1));
    int64_t n = value >= 1.    ? maximum
                : value <= -1. ? minimum
                               : int64_t(std::llround(value * scale));
    n = std::clamp(n, minimum, maximum);
    uint64_t packed = uint64_t(n) << (bits - valid_bits);
    if (f.sample_type == AUD_IO_U8)
        packed = (packed + 128) & 255;
    std::memcpy(data, &packed, sample_bytes(f.sample_type));
}
} // namespace impl

struct aud_io_sender {
    impl::fs::path root;
    impl::Handle name_claim;
    impl::Descriptor descriptor{};
    std::unique_ptr<impl::Mapping> mapping;
    uint64_t position = 0;
    ~aud_io_sender() {
        if (mapping) {
            impl::store(mapping->wire->header.alive, 0);
            DeleteFileW((root / (impl::file_name(descriptor.source.name) + ".source")).c_str());
            DeleteFileW(impl::alias_path(root, descriptor).c_str());
            DeleteFileW(impl::session_alias_path(root, descriptor).c_str());
        }
    }
};
struct aud_io_receiver {
    impl::fs::path root;
    std::unique_ptr<impl::DirectoryWatch> watch;
    impl::Handle stop, changed, source_process;
    std::thread worker;
    std::mutex mutex;
    std::string selector;
    aud_io_format output{};
    bool native = false;
    std::unique_ptr<impl::Mapping> owned;
    // A single reader can protect at most one old view. Two fixed slots avoid
    // allocation failures during publication and unbounded retirement queues.
    std::array<std::unique_ptr<impl::Mapping>, 2> retired;
    std::atomic<impl::Mapping *> current{nullptr}, hazard{nullptr};
    aud_io_source selected{};
    // Reader-owned state: only read() mutates these, never control code.
    uint64_t last_generation = 0;
    double cursor = 0;
    bool primed = false;
    void refresh() {
        const auto found = impl::find_source(root, selector.c_str());
        if (found && owned && selected.generation == found->source.generation &&
            std::strcmp(selected.name, found->source.name) == 0) {
            selected = found->source;
            collect();
            return;
        }
        if (!found) {
            replace(nullptr, {});
            source_process = impl::Handle();
            return;
        }
        try {
            auto proc = impl::process(*found);
            auto next = impl::Mapping::open(*found, true);
            replace(std::move(next), found->source);
            source_process = std::move(proc);
        } catch (...) {
            replace(nullptr, {});
            source_process = impl::Handle();
        }
    }
    void collect() {
        auto *protected_view = hazard.load();
        for (auto &view : retired)
            if (view.get() != protected_view)
                view.reset();
    }
    void replace(std::unique_ptr<impl::Mapping> next, aud_io_source info) {
        collect();
        std::unique_ptr<impl::Mapping> *retirement_slot = nullptr;
        for (auto &slot : retired)
            if (!slot) {
                retirement_slot = &slot;
                break;
            }
        current.store(next.get());
        if (owned)
            *retirement_slot = std::move(owned);
        owned = std::move(next);
        selected = info;
        collect();
    }
    void run() noexcept {
        for (;;) {
            try {
                impl::ensure_directory_watch(watch, root);
                HANDLE handles[4] = {stop.h, changed.h, nullptr, nullptr};
                DWORD count = 2;
                if (watch)
                    handles[count++] = watch->event.h;
                impl::Handle process_copy;
                {
                    std::lock_guard lock(mutex);
                    if (source_process.h) {
                        HANDLE copy = nullptr;
                        impl::require(DuplicateHandle(GetCurrentProcess(), source_process.h,
                                                      GetCurrentProcess(), &copy, 0, FALSE,
                                                      DUPLICATE_SAME_ACCESS) != 0,
                                      "Cannot retain source process");
                        process_copy = impl::Handle(copy);
                        handles[count++] = process_copy.h;
                    }
                }
                DWORD result = WaitForMultipleObjects(count, handles, FALSE, impl::discovery_recheck_ms);
                if (result == WAIT_OBJECT_0)
                    break;
                if (watch && result == WAIT_OBJECT_0 + 2)
                    watch->next();
                if (result == WAIT_FAILED)
                    throw std::runtime_error("Receiver discovery wait failed");
                std::lock_guard lock(mutex);
                refresh();
            } catch (...) {
                watch.reset();
                if (WaitForSingleObject(stop.h, impl::discovery_recheck_ms) == WAIT_OBJECT_0)
                    break;
            }
        }
    }
    ~aud_io_receiver() {
        if (stop.h)
            SetEvent(stop.h);
        if (worker.joinable())
            worker.join();
    }
};

namespace impl {
struct ProcessWait {
    Handle process_handle;
    HANDLE registration = nullptr;
    static void CALLBACK signal(void *context, BOOLEAN) { SetEvent(static_cast<HANDLE>(context)); }
    ProcessWait(const Descriptor &d, HANDLE event) : process_handle(process(d)) {
        require(RegisterWaitForSingleObject(&registration, process_handle.h, signal, event,
                                            INFINITE, WT_EXECUTEONLYONCE) != 0,
                "Cannot watch source exit");
    }
    ~ProcessWait() {
        if (registration)
            UnregisterWaitEx(registration, INVALID_HANDLE_VALUE);
    }
};
} // namespace impl
struct aud_io_watch {
    impl::fs::path root;
    std::unique_ptr<impl::DirectoryWatch> directory_watch;
    impl::Handle stop, exit_event;
    std::thread worker;
    aud_io_sources_changed callback = nullptr;
    aud_io_aliases_changed alias_callback = nullptr;
    void *user = nullptr;
    void run() noexcept {
        std::vector<std::unique_ptr<impl::ProcessWait>> waits;
        std::vector<aud_io_source> previous;
        std::vector<aud_io_source_alias> previous_aliases;
        bool first = true;
        for (;;) {
            try {
                impl::ensure_directory_watch(directory_watch, root);
                auto sources = impl::enumerate(root);
                std::vector<aud_io_source> snapshot;
                std::vector<aud_io_source_alias> aliases;
                waits.clear();
                ResetEvent(exit_event.h);
                for (const auto &source : sources) {
                    const auto &d = source.descriptor;
                    if (callback)
                        snapshot.push_back(d.source);
                    else
                        aliases.push_back(impl::read_alias(root, source));
                    try {
                        waits.push_back(std::make_unique<impl::ProcessWait>(d, exit_event.h));
                    } catch (...) {
                        // The source can exit between enumeration and registration.
                        // The next reconciliation will remove it.
                    }
                }
                bool differs = first || snapshot.size() != previous.size() ||
                               (!snapshot.empty() &&
                                std::memcmp(snapshot.data(), previous.data(),
                                            snapshot.size() * sizeof(aud_io_source)) != 0);
                if (callback && differs) {
                    callback(user, snapshot.data(), uint32_t(snapshot.size()));
                    previous = std::move(snapshot);
                }
                if (alias_callback && (first || aliases.size() != previous_aliases.size() ||
                    (!aliases.empty() && std::memcmp(aliases.data(), previous_aliases.data(),
                        aliases.size() * sizeof(aud_io_source_alias)) != 0))) {
                    alias_callback(user, aliases.data(), uint32_t(aliases.size()));
                    previous_aliases = std::move(aliases);
                }
                first = false;
                HANDLE handles[] = {stop.h, exit_event.h, directory_watch ? directory_watch->event.h : nullptr};
                DWORD result = WaitForMultipleObjects(directory_watch ? 3 : 2, handles, FALSE,
                                                      impl::discovery_recheck_ms);
                if (result == WAIT_OBJECT_0)
                    break;
                if (directory_watch && result == WAIT_OBJECT_0 + 2)
                    directory_watch->next();
                if (result == WAIT_FAILED)
                    throw std::runtime_error("Source discovery wait failed");
            } catch (...) {
                directory_watch.reset();
                if (WaitForSingleObject(stop.h, impl::discovery_recheck_ms) == WAIT_OBJECT_0)
                    break;
            }
        }
    }
    ~aud_io_watch() {
        if (stop.h)
            SetEvent(stop.h);
        if (worker.joinable())
            worker.join();
    }
};

extern "C" {
const char *aud_io_version() { return AUD_IO_VERSION; }
const char *aud_io_last_error() { return impl::error.c_str(); }
uint32_t aud_io_sample_bytes(uint32_t t) { return impl::sample_bytes(t); }
int aud_io_list_sources(aud_io_source **sources, uint32_t *count) {
    if (!sources || !count)
        return AUD_IO_INVALID;
    *sources = nullptr;
    *count = 0;
    return impl::control([&] {
        auto list = impl::enumerate(impl::directory());
        auto data = std::make_unique<aud_io_source[]>(list.size());
        for (size_t i = 0; i < list.size(); ++i)
            data[i] = list[i].descriptor.source;
        *count = uint32_t(list.size());
        *sources = data.release();
    });
}
void aud_io_free_sources(aud_io_source *p) { delete[] p; }
int aud_io_get_source(const char *name, aud_io_source *out) {
    if (!out || !impl::valid_name(name))
        return AUD_IO_INVALID;
    *out = {};
    bool found = false;
    int status = impl::control([&] {
        if (const auto descriptor = impl::find_source(impl::directory(), name)) {
            *out = descriptor->source;
            found = true;
        }
    });
    return status != AUD_IO_OK ? status : found ? AUD_IO_OK : AUD_IO_NOT_FOUND;
}
int aud_io_sender_open(const char *name, const aud_io_format *format, aud_io_sender **out) {
    if (!out || !format || !impl::valid(*format))
        return AUD_IO_INVALID;
    *out = nullptr;
    return impl::control([&] {
        auto s = std::make_unique<aud_io_sender>();
        s->root = impl::directory();
        auto actual_name = impl::reserve_name(s->root, name, s->name_claim);
        std::memcpy(s->descriptor.source.name, actual_name.c_str(), actual_name.size() + 1);
        s->descriptor.pid = GetCurrentProcessId();
        s->descriptor.process_birth = impl::birth(GetCurrentProcess());
        s->descriptor.source.format = *format;
        s->descriptor.source.generation = impl::random_id();
        // Clear any leftover metadata before reusing a name within this process.
        if (impl::fs::exists(impl::alias_path(s->root, s->descriptor)))
            impl::publish_alias(s->root, s->descriptor, "");
        s->mapping = impl::Mapping::create(s->descriptor);
        impl::publish(s->root, s->descriptor);
        *out = s.release();
    });
}
int aud_io_sender_set_alias(aud_io_sender *sender, const char *alias) {
    if (!sender)
        return AUD_IO_INVALID;
    if (!alias)
        alias = "";
    return impl::control([&] {
        impl::require(std::strlen(alias) < AUD_IO_ALIAS_CAPACITY && impl::valid_alias(alias),
                      "Alias must be valid UTF-8 and at most 1024 bytes");
        impl::publish_alias(sender->root, sender->descriptor, alias);
    });
}
int aud_io_sender_info(aud_io_sender *s, aud_io_source *out) {
    if (!s || !out)
        return AUD_IO_INVALID;
    *out = s->descriptor.source;
    return AUD_IO_OK;
}
int aud_io_sender_set_format(aud_io_sender *s, const aud_io_format *f) {
    if (!s || !f || !impl::valid(*f))
        return AUD_IO_INVALID;
    return impl::control([&] {
        if (impl::same_format(s->descriptor.source.format, *f))
            return;
        auto d = s->descriptor;
        d.source.format = *f;
        d.source.generation = impl::random_id();
        // Commit the header before its directory notification. Failed descriptor
        // publication restores the previous format and position without changing PCM.
        s->mapping->commit(*f);
        impl::configure(s->mapping->wire->header, d);
        try {
            impl::publish(s->root, d);
        } catch (...) {
            impl::configure(s->mapping->wire->header, s->descriptor, s->position);
            throw;
        }
        s->descriptor = d;
        s->position = 0;
    });
}
void aud_io_sender_close(aud_io_sender *s) { delete s; }
uint32_t aud_io_sender_write(aud_io_sender *s, const void *pcm, uint64_t bytes, uint32_t frames) {
    if (!s || !pcm || frames > impl::max_frames)
        return 0;
    auto &m = *s->mapping;
    auto l = impl::layout(s->descriptor.source.format);
    uint32_t stride = l.bytes;
    if (bytes < uint64_t(stride) * frames || uint64_t(stride) * frames > impl::payload_bytes ||
        s->position >= (uint64_t(1) << 62) - frames)
        return 0;
    const auto *data = static_cast<const uint8_t *>(pcm);
    for (uint32_t i = 0; i < frames; ++i) {
        uint64_t pos = s->position + i;
        uint32_t slot = uint32_t(pos % l.frames);
        impl::store(m.wire->sequences[slot], pos * 2 + 1);
        for (uint32_t word = 0; word < l.words; ++word) {
            uint64_t value = 0;
            std::memcpy(&value, data + uint64_t(i) * stride + size_t(word) * 8,
                        std::min(8u, stride - word * 8));
            impl::store(m.wire->payload[size_t(slot) * l.words + word], value);
        }
        impl::store(m.wire->sequences[slot], pos * 2 + 2);
    }
    s->position += frames;
    impl::store(m.wire->header.head, s->position);
    return frames;
}
int aud_io_receiver_open(const char *selector, const aud_io_format *output, aud_io_receiver **out) {
    if (!impl::valid_name(selector) || !out || (output && !impl::valid(*output)))
        return AUD_IO_INVALID;
    *out = nullptr;
    int result = impl::control([&] {
        auto r = std::make_unique<aud_io_receiver>();
        r->root = impl::directory();
        r->selector = selector;
        r->native = output == nullptr;
        if (output)
            r->output = *output;
        impl::ensure_directory_watch(r->watch, r->root);
        r->stop = impl::Handle(CreateEventW(nullptr, TRUE, FALSE, nullptr));
        r->changed = impl::Handle(CreateEventW(nullptr, FALSE, FALSE, nullptr));
        impl::require(r->stop.h && r->changed.h, "Cannot create receiver control events");
        r->refresh();
        r->worker = std::thread([p = r.get()] { p->run(); });
        *out = r.release();
    });
    return result;
}
int aud_io_receiver_set_source(aud_io_receiver *r, const char *selector) {
    if (!r || !impl::valid_name(selector))
        return AUD_IO_INVALID;
    return impl::control([&] {
        std::lock_guard lock(r->mutex);
        r->selector = selector;
        r->refresh();
        SetEvent(r->changed.h);
    });
}
int aud_io_receiver_info(aud_io_receiver *r, aud_io_source *out) {
    if (!r || !out)
        return AUD_IO_INVALID;
    std::lock_guard lock(r->mutex);
    aud_io_format format{};
    uint64_t generation = 0;
    if (!r->owned || !impl::snapshot(r->owned->wire->header, format, generation) ||
        !impl::same_format(format, r->owned->prepared))
        return AUD_IO_NOT_FOUND;
    *out = r->selected;
    out->format = format;
    out->generation = generation;
    return AUD_IO_OK;
}
void aud_io_receiver_close(aud_io_receiver *r) { delete r; }
aud_io_read_result aud_io_receiver_read(aud_io_receiver *r, void *pcm, uint64_t bytes,
                                        uint32_t frames) {
    aud_io_read_result result{};
    result.flags = AUD_IO_WAITING;
    if (!r || !pcm || frames > impl::max_frames || bytes > impl::payload_bytes)
        return result;
    int silence = !r->native && r->output.sample_type == AUD_IO_U8 ? 128 : 0;
    std::memset(pcm, silence, size_t(bytes));
    impl::Pin pin(r->current, r->hazard);
    auto *m = pin.value;
    if (!r->native)
        result.format = r->output;
    if (!m || impl::load(m->wire->header.alive) != 1) {
        r->primed = false;
        return result;
    }
    aud_io_format source{};
    uint64_t generation = 0;
    if (!impl::snapshot(m->wire->header, source, generation))
        return result;
    if (!impl::same_format(source, m->prepared))
        return result;
    auto output = r->native ? source : r->output;
    result.format = output;
    result.generation = generation;
    result.flags = 0;
    uint32_t stride = impl::frame_bytes(output);
    frames = uint32_t(std::min<uint64_t>(frames, bytes / stride));
    auto head = impl::load(m->wire->header.head);
    auto l = impl::layout(source);
    double target = std::min(double(source.sample_rate) * .020, double(l.frames) / 4);
    if (r->last_generation != result.generation) {
        r->last_generation = result.generation;
        r->primed = false;
        // Start at attachment, not in the source's pre-existing history. This
        // also prevents replaying a paused source's old tail to a late joiner.
        r->cursor = double(generation == m->initial_generation ? m->initial_head : 0);
        result.flags |= AUD_IO_DISCONTINUITY;
    }
    if (double(head) - r->cursor > l.frames) {
        r->cursor = std::max(0., double(head) - target);
        result.flags |= AUD_IO_DISCONTINUITY;
    }
    if (!r->primed) {
        if (!r->native && double(head) - r->cursor < target) {
            result.flags |= AUD_IO_WAITING;
            return result;
        }
        r->primed = true;
    }
    auto *out = static_cast<uint8_t *>(pcm);
    if (r->native) {
        for (uint32_t i = 0; i < frames; ++i) {
            auto index = uint64_t(r->cursor);
            if (index >= head)
                break;
            if (!impl::frame(*m, index, l, m->scratch_a.data())) {
                result.flags |= AUD_IO_DISCONTINUITY;
                break;
            }
            std::memcpy(out + uint64_t(i) * stride, m->scratch_a.data(), stride);
            r->cursor += 1;
            ++result.frames;
        }
    } else {
        double ratio = double(source.sample_rate) / output.sample_rate;
        double correction = std::clamp(
            (double(head) - r->cursor - target) / std::max(1., target) * .0001, -.002, .002);
        // Same-rate, short snapshots retain exact sample placement; drift
        // adaptation starts only outside a 25% occupancy deadband.
        if (std::abs(double(head) - r->cursor - target) < target * .25)
            correction = 0;
        double step = ratio * (1. + correction);
        uint32_t sb = impl::sample_bytes(source.sample_type),
                 ob = impl::sample_bytes(output.sample_type);
        for (uint32_t i = 0; i < frames; ++i) {
            uint64_t index = uint64_t(r->cursor);
            double frac = r->cursor - double(index);
            if (index >= head || (frac > 1e-9 && index + 1 >= head))
                break;
            if (!impl::frame(*m, index, l, m->scratch_a.data()) ||
                (frac > 1e-9 && !impl::frame(*m, index + 1, l, m->scratch_b.data()))) {
                result.flags |= AUD_IO_DISCONTINUITY;
                break;
            }
            auto value = [&](uint32_t ch) {
                double x = impl::decode(m->scratch_a.data() + size_t(ch) * sb, source.sample_type);
                if (frac > 1e-9)
                    x += (impl::decode(m->scratch_b.data() + size_t(ch) * sb, source.sample_type) -
                          x) *
                         frac;
                return x;
            };
            for (uint32_t ch = 0; ch < output.channels; ++ch) {
                double x = 0;
                if (output.channels == 1 && source.channels == 2)
                    x = (value(0) + value(1)) * .5;
                else if (source.channels == 1)
                    x = value(0);
                else if (ch < source.channels)
                    x = value(ch);
                impl::encode(out + uint64_t(i) * stride + size_t(ch) * ob, output, x);
            }
            r->cursor += step;
            ++result.frames;
        }
    }
    // A format change or restart may race the copy. Reject the whole call so
    // bytes from two generations are never returned under one format label.
    if (impl::load(m->wire->header.generation) != generation ||
        impl::load(m->wire->header.alive) != 1) {
        std::memset(pcm, silence, size_t(bytes));
        result.frames = 0;
        result.flags = AUD_IO_WAITING | AUD_IO_DISCONTINUITY;
        r->primed = false;
    }
    if (result.frames < frames)
        result.flags |= AUD_IO_UNDERRUN;
    return result;
}
static int open_watch(aud_io_sources_changed callback, aud_io_aliases_changed alias_callback,
                      void *user, aud_io_watch **out) {
    if ((!callback && !alias_callback) || !out)
        return AUD_IO_INVALID;
    *out = nullptr;
    return impl::control([&] {
        auto w = std::make_unique<aud_io_watch>();
        w->root = impl::directory();
        w->callback = callback;
        w->alias_callback = alias_callback;
        w->user = user;
        w->stop = impl::Handle(CreateEventW(nullptr, TRUE, FALSE, nullptr));
        w->exit_event = impl::Handle(CreateEventW(nullptr, TRUE, FALSE, nullptr));
        impl::require(w->stop.h && w->exit_event.h, "Cannot create discovery control events");
        w->worker = std::thread([p = w.get()] { p->run(); });
        *out = w.release();
    });
}
int aud_io_watch_sources(aud_io_sources_changed callback, void *user, aud_io_watch **out) {
    return open_watch(callback, nullptr, user, out);
}
int aud_io_list_source_aliases(aud_io_aliases_changed callback, void *user) {
    if (!callback)
        return AUD_IO_INVALID;
    return impl::control([&] {
        const auto root = impl::directory();
        const auto sources = impl::enumerate(root);
        std::vector<aud_io_source_alias> aliases;
        aliases.reserve(sources.size());
        for (const auto &source : sources)
            aliases.push_back(impl::read_alias(root, source));
        callback(user, aliases.data(), uint32_t(aliases.size()));
    });
}
int aud_io_watch_source_aliases(aud_io_aliases_changed callback, void *user, aud_io_watch **out) {
    return open_watch(nullptr, callback, user, out);
}
void aud_io_watch_close(aud_io_watch *w) { delete w; }
} // extern C
