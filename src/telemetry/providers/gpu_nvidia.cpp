#include "providers/gpu_nvidia.hpp"
#include "logger.hpp"
#include "sysfs_util.hpp"
#include "telemetry.hpp"

#include <dlfcn.h>
#include <algorithm>
#include <cmath>
#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <filesystem>

namespace fs = std::filesystem;

namespace dolphin_hud {

namespace {

constexpr int NVML_SUCCESS = nvml_const::kSuccess;
constexpr int NVML_TEMPERATURE_GPU = 0;
constexpr int NVML_CLOCK_GRAPHICS = 0;
constexpr int NVML_CLOCK_MEM = 2;

struct NvmlUtilization {
  unsigned int gpu;
  unsigned int memory;
};

struct NvmlMemory {
  unsigned long long total;
  unsigned long long free;
  unsigned long long used;
};

struct NvmlPciInfo {
  char busIdLegacy[16];
  unsigned int domain;
  unsigned int bus;
  unsigned int device;
  unsigned int pciDeviceId;
  unsigned int pciSubSystemId;
  char busId[32];
};

bool extract_power_mw_field(const NvmlFieldValue& field, float& out_watts) noexcept {
  if (field.nvmlReturn != NVML_SUCCESS) return false;
  double mw = 0.0;
  switch (field.valueType) {
    case nvml_const::kValueTypeUnsignedInt:
      mw = static_cast<double>(field.value.uiVal);
      break;
    case nvml_const::kValueTypeUnsignedLongLong:
      mw = static_cast<double>(field.value.ullVal);
      break;
    case nvml_const::kValueTypeDouble:
      mw = field.value.dVal;
      break;
    default:
      return false;
  }
  if (!std::isfinite(mw) || mw <= 0.0) return false;
  double w = mw / 1000.0;
  if (w <= 0.0 || w > static_cast<double>(nvml_const::kMaxReasonablePowerW)) return false;
  out_watts = static_cast<float>(w);
  return true;
}

}  // namespace

NvidiaGpuProvider::NvidiaGpuProvider() = default;

NvidiaGpuProvider::~NvidiaGpuProvider() { shutdown(); }

bool NvidiaGpuProvider::is_d3cold_suspended() const noexcept {
  std::error_code ec;
  bool has_nvidia_card = false;
  bool all_susp = true;

  // 1. Check /sys/bus/pci/devices
  std::string pci_base = root_prefix_ + "/sys/bus/pci/devices";
  if (fs::exists(pci_base, ec)) {
    for (const auto& entry : fs::directory_iterator(pci_base, ec)) {
      fs::path dev_dir = entry.path();
      char vbuf[32] = {0};
      if (read_sysfs_buf((dev_dir / "vendor").c_str(), vbuf, sizeof(vbuf))) {
        if (std::strcmp(vbuf, "0x10de") == 0 || std::strtoul(vbuf, nullptr, 16) == 0x10de) {
          has_nvidia_card = true;
          char pbuf[32] = {0};
          if (read_sysfs_buf((dev_dir / "power/runtime_status").c_str(), pbuf, sizeof(pbuf))) {
            if (std::strcmp(pbuf, "suspended") != 0 && std::strstr(pbuf, "suspended") == nullptr) {
              all_susp = false;
            }
          } else {
            all_susp = false;
          }
        }
      }
    }
  }

  // 2. Check /sys/class/drm
  std::string drm_base = root_prefix_ + "/sys/class/drm";
  if (fs::exists(drm_base, ec)) {
    for (int card_idx = 0; card_idx < 8; ++card_idx) {
      fs::path dev_dir = fs::path(drm_base) / ("card" + std::to_string(card_idx)) / "device";
      if (!fs::exists(dev_dir, ec)) continue;
      char vbuf[32] = {0};
      if (read_sysfs_buf((dev_dir / "vendor").c_str(), vbuf, sizeof(vbuf))) {
        if (std::strcmp(vbuf, "0x10de") == 0 || std::strtoul(vbuf, nullptr, 16) == 0x10de) {
          has_nvidia_card = true;
          char pbuf[32] = {0};
          if (read_sysfs_buf((dev_dir / "power/runtime_status").c_str(), pbuf, sizeof(pbuf))) {
            if (std::strcmp(pbuf, "suspended") != 0 && std::strstr(pbuf, "suspended") == nullptr) {
              all_susp = false;
            }
          } else {
            all_susp = false;
          }
        }
      }
    }
  }

  return has_nvidia_card && all_susp;
}

bool NvidiaGpuProvider::init(const std::string& root_prefix, uint32_t vendor_id, uint32_t device_id,
                             const NvmlDispatch* mock_dispatch) {
  shutdown();
  if (!root_prefix.empty()) {
    root_prefix_ = root_prefix;
  }

  if (vendor_id != 0 && vendor_id != 0x10de) {
    return false;
  }

  if (mock_dispatch) {
    nvml_ = *mock_dispatch;
  } else {
    // Optimus D3cold Protection: Check if all NVIDIA cards are in D3cold (suspended)
    bool nvidia_all_suspended = is_d3cold_suspended();

    bool allow_nvml = root_prefix_.empty();
    if (nvidia_all_suspended && vendor_id != 0x10de) {
      allow_nvml = false;
    }

    if (!allow_nvml) {
      return false;
    }

    const char* nvml_candidates[] = {
        "libnvidia-ml.so.1",
        "libnvidia-ml.so",
        "/usr/lib/x86_64-linux-gnu/nvidia/current/libnvidia-ml.so.1",
        "/run/host/usr/lib/x86_64-linux-gnu/libnvidia-ml.so.1",
        "/run/host/usr/lib64/libnvidia-ml.so.1",
        "/run/host/usr/lib/libnvidia-ml.so.1",
        "/run/host/usr/lib/x86_64-linux-gnu/nvidia/current/libnvidia-ml.so.1"};
    for (const char* path : nvml_candidates) {
      nvml_lib_ = dlopen(path, RTLD_LAZY | RTLD_LOCAL);
      if (nvml_lib_) break;
    }

    if (!nvml_lib_) {
      if (!logged_dlopen_fail_) {
        logged_dlopen_fail_ = true;
        DOLPHIN_HUD_LOG_WARN(log::Subsystem::Telemetry,
                             "Failed to load libnvidia-ml.so.1; falling back to DRM sysfs");
      }
      return false;
    }

    nvml_.nvmlInit_v2 = reinterpret_cast<int (*)()>(dlsym(nvml_lib_, "nvmlInit_v2"));
    nvml_.nvmlShutdown = reinterpret_cast<int (*)()>(dlsym(nvml_lib_, "nvmlShutdown"));
    nvml_.nvmlSystemGetDriverVersion = reinterpret_cast<int (*)(char*, unsigned int)>(
        dlsym(nvml_lib_, "nvmlSystemGetDriverVersion"));
    nvml_.nvmlDeviceGetCount_v2 =
        reinterpret_cast<int (*)(unsigned int*)>(dlsym(nvml_lib_, "nvmlDeviceGetCount_v2"));
    nvml_.nvmlDeviceGetHandleByIndex_v2 = reinterpret_cast<int (*)(unsigned int, void**)>(
        dlsym(nvml_lib_, "nvmlDeviceGetHandleByIndex_v2"));
    nvml_.nvmlDeviceGetName = reinterpret_cast<int (*)(void*, char*, unsigned int)>(
        dlsym(nvml_lib_, "nvmlDeviceGetName"));
    nvml_.nvmlDeviceGetUtilizationRates =
        reinterpret_cast<int (*)(void*, void*)>(dlsym(nvml_lib_, "nvmlDeviceGetUtilizationRates"));
    nvml_.nvmlDeviceGetMemoryInfo =
        reinterpret_cast<int (*)(void*, void*)>(dlsym(nvml_lib_, "nvmlDeviceGetMemoryInfo"));
    nvml_.nvmlDeviceGetTemperature = reinterpret_cast<int (*)(void*, int, unsigned int*)>(
        dlsym(nvml_lib_, "nvmlDeviceGetTemperature"));
    nvml_.nvmlDeviceGetFanSpeed =
        reinterpret_cast<int (*)(void*, unsigned int*)>(dlsym(nvml_lib_, "nvmlDeviceGetFanSpeed"));
    nvml_.nvmlDeviceGetPowerUsage = reinterpret_cast<int (*)(void*, unsigned int*)>(
        dlsym(nvml_lib_, "nvmlDeviceGetPowerUsage"));
    nvml_.nvmlDeviceGetFieldValues = reinterpret_cast<int (*)(void*, int, NvmlFieldValue*)>(
        dlsym(nvml_lib_, "nvmlDeviceGetFieldValues"));
    nvml_.nvmlDeviceGetTotalEnergyConsumption =
        reinterpret_cast<int (*)(void*, unsigned long long*)>(
            dlsym(nvml_lib_, "nvmlDeviceGetTotalEnergyConsumption"));
    nvml_.nvmlDeviceGetClockInfo = reinterpret_cast<int (*)(void*, int, unsigned int*)>(
        dlsym(nvml_lib_, "nvmlDeviceGetClockInfo"));
    nvml_.nvmlDeviceGetMemoryBusWidth = reinterpret_cast<int (*)(void*, unsigned int*)>(
        dlsym(nvml_lib_, "nvmlDeviceGetMemoryBusWidth"));
    nvml_.nvmlDeviceGetPciInfo =
        reinterpret_cast<int (*)(void*, void*)>(dlsym(nvml_lib_, "nvmlDeviceGetPciInfo_v3"));
    if (!nvml_.nvmlDeviceGetPciInfo) {
      nvml_.nvmlDeviceGetPciInfo =
          reinterpret_cast<int (*)(void*, void*)>(dlsym(nvml_lib_, "nvmlDeviceGetPciInfo"));
    }
  }

  if (!nvml_.nvmlInit_v2 || !nvml_.nvmlDeviceGetHandleByIndex_v2) {
    if (!logged_init_fail_) {
      logged_init_fail_ = true;
      DOLPHIN_HUD_LOG_WARN(log::Subsystem::Telemetry, "NVML required symbols missing");
    }
    shutdown();
    return false;
  }

  int init_ret = nvml_.nvmlInit_v2();
  if (init_ret != NVML_SUCCESS) {
    if (!logged_init_fail_) {
      logged_init_fail_ = true;
      DOLPHIN_HUD_LOG_WARN(log::Subsystem::Telemetry, "nvmlInit_v2 failed with code %d", init_ret);
    }
    shutdown();
    return false;
  }

  nvml_initialized_ = true;
  unsigned int dev_count = 1;
  if (nvml_.nvmlDeviceGetCount_v2) {
    unsigned int cnt = 0;
    if (nvml_.nvmlDeviceGetCount_v2(&cnt) == NVML_SUCCESS && cnt > 0) {
      dev_count = std::min(cnt, 8U);
    }
  }

  void* best_handle = nullptr;
  unsigned long long best_vram = 0;
  for (unsigned int idx = 0; idx < dev_count; ++idx) {
    void* h = nullptr;
    if (nvml_.nvmlDeviceGetHandleByIndex_v2(idx, &h) == NVML_SUCCESS && h) {
      if (device_id != 0 && nvml_.nvmlDeviceGetPciInfo) {
        NvmlPciInfo pci{};
        if (nvml_.nvmlDeviceGetPciInfo(h, &pci) == NVML_SUCCESS) {
          uint32_t dev_id_hi = (pci.pciDeviceId >> 16u) & 0xFFFFu;
          uint32_t dev_id_lo = pci.pciDeviceId & 0xFFFFu;
          if (dev_id_hi == device_id || dev_id_lo == device_id) {
            best_handle = h;
            break;
          }
        }
      }
      unsigned long long total_vram = 0;
      if (nvml_.nvmlDeviceGetMemoryInfo) {
        NvmlMemory mem{};
        if (nvml_.nvmlDeviceGetMemoryInfo(h, &mem) == NVML_SUCCESS) {
          total_vram = mem.total;
        }
      }
      if (!best_handle || total_vram > best_vram) {
        best_handle = h;
        best_vram = total_vram;
      }
    }
  }

  nvml_device_ = best_handle;
  if (!nvml_device_) {
    shutdown();
    return false;
  }

  if (nvml_.nvmlDeviceGetName) {
    char raw_gpu[96] = {0};
    if (nvml_.nvmlDeviceGetName(nvml_device_, raw_gpu, sizeof(raw_gpu)) == NVML_SUCCESS) {
      clean_hardware_name(raw_gpu, gpu_name_, sizeof(gpu_name_));
    }
  }
  if (nvml_.nvmlSystemGetDriverVersion) {
    char drv[32] = {0};
    if (nvml_.nvmlSystemGetDriverVersion(drv, sizeof(drv)) == NVML_SUCCESS) {
      std::snprintf(gpu_driver_version_, sizeof(gpu_driver_version_), "%s", drv);
    }
  }
  unsigned int bw_bits = 0;
  if (nvml_.nvmlDeviceGetMemoryBusWidth &&
      nvml_.nvmlDeviceGetMemoryBusWidth(nvml_device_, &bw_bits) == NVML_SUCCESS && bw_bits > 0) {
    gpu_bus_width_bits_ = bw_bits;
  }

  return true;
}

bool NvidiaGpuProvider::resolve_power_w(float& out_watts, bool& out_explicit_zero) noexcept {
  out_explicit_zero = false;
  int pwr_ret = -1;
  unsigned int power_mw = 0;

  // Tier 1: Classic nvmlDeviceGetPowerUsage (mW)
  if (nvml_.nvmlDeviceGetPowerUsage) {
    pwr_ret = nvml_.nvmlDeviceGetPowerUsage(nvml_device_, &power_mw);
    if (pwr_ret == NVML_SUCCESS) {
      if (power_mw > 0) {
        float w = static_cast<float>(power_mw) / 1000.0f;
        if (std::isfinite(w) && w > 0.0f && w <= nvml_const::kMaxReasonablePowerW) {
          out_watts = w;
          active_power_source_.store("nvmlDeviceGetPowerUsage", std::memory_order_relaxed);
          return true;
        }
      } else {
        out_explicit_zero = true;
      }
    }
  }

  // Tier 2: nvmlDeviceGetFieldValues (POWER_AVERAGE=185, POWER_INSTANT=186, GPU scope=0)
  int field_ret = -1;
  if (nvml_.nvmlDeviceGetFieldValues) {
    NvmlFieldValue fields[2]{};
    fields[0].fieldId = nvml_const::kFieldDevPowerAverage;
    fields[0].scopeId = nvml_const::kPowerScopeGpu;
    fields[1].fieldId = nvml_const::kFieldDevPowerInstant;
    fields[1].scopeId = nvml_const::kPowerScopeGpu;

    field_ret = nvml_.nvmlDeviceGetFieldValues(nvml_device_, 2, fields);
    if (field_ret == NVML_SUCCESS) {
      float field_w = 0.0f;
      if (extract_power_mw_field(fields[0], field_w)) {
        out_watts = field_w;
        active_power_source_.store("nvmlFieldAvg", std::memory_order_relaxed);
        if (!logged_power_fallback_) {
          logged_power_fallback_ = true;
          DOLPHIN_HUD_LOG_WARN(log::Subsystem::Telemetry,
                               "nvmlDeviceGetPowerUsage returned ret=%d mw=%u; using "
                               "NVML_FI_DEV_POWER_AVERAGE fallback",
                               pwr_ret, power_mw);
        }
        return true;
      }
      if (extract_power_mw_field(fields[1], field_w)) {
        out_watts = field_w;
        active_power_source_.store("nvmlFieldInstant", std::memory_order_relaxed);
        if (!logged_power_fallback_) {
          logged_power_fallback_ = true;
          DOLPHIN_HUD_LOG_WARN(log::Subsystem::Telemetry,
                               "nvmlDeviceGetPowerUsage returned ret=%d mw=%u; using "
                               "NVML_FI_DEV_POWER_INSTANT fallback",
                               pwr_ret, power_mw);
        }
        return true;
      }
    }
  }

  // Tier 3: nvmlDeviceGetTotalEnergyConsumption delta (mJ / s)
  int energy_ret = -1;
  if (nvml_.nvmlDeviceGetTotalEnergyConsumption) {
    unsigned long long curr_mj = 0;
    energy_ret = nvml_.nvmlDeviceGetTotalEnergyConsumption(nvml_device_, &curr_mj);
    if (energy_ret == NVML_SUCCESS) {
      auto now = std::chrono::steady_clock::now();
      bool has_baseline = (prev_energy_time_.time_since_epoch().count() != 0);
      uint64_t prev_mj = prev_energy_mj_;
      auto prev_time = prev_energy_time_;
      prev_energy_mj_ = static_cast<uint64_t>(curr_mj);
      prev_energy_time_ = now;

      if (!has_baseline) {
        // Baseline sample recorded cleanly; wait for next poll to compute delta wattage
        return false;
      }

      if (static_cast<uint64_t>(curr_mj) >= prev_mj) {
        double dt_sec = std::chrono::duration<double>(now - prev_time).count();
        if (dt_sec >= 0.05) {
          double w =
              (static_cast<double>(static_cast<uint64_t>(curr_mj) - prev_mj) / 1000.0) / dt_sec;
          if (std::isfinite(w) && w > 0.0 &&
              w <= static_cast<double>(nvml_const::kMaxReasonablePowerW)) {
            out_watts = static_cast<float>(w);
            active_power_source_.store("nvmlEnergyDelta", std::memory_order_relaxed);
            if (!logged_power_fallback_) {
              logged_power_fallback_ = true;
              DOLPHIN_HUD_LOG_WARN(log::Subsystem::Telemetry,
                                   "nvmlDeviceGetPowerUsage returned ret=%d mw=%u; using "
                                   "nvmlDeviceGetTotalEnergyConsumption fallback",
                                   pwr_ret, power_mw);
            }
            return true;
          }
        }
      }
    }
  }

  active_power_source_.store("unavailable", std::memory_order_relaxed);
  if (!logged_power_fail_ && !out_explicit_zero) {
    logged_power_fail_ = true;
    DOLPHIN_HUD_LOG_WARN(
        log::Subsystem::Telemetry,
        "NVML GPU power unavailable (usage_ret=%d mw=%u, field_ret=%d, energy_ret=%d)", pwr_ret,
        power_mw, field_ret, energy_ret);
  }
  return false;
}

void NvidiaGpuProvider::poll(HardwareTelemetryData& out_data) {
  if (!nvml_initialized_ || !nvml_device_) return;

  NvmlUtilization util{};
  NvmlMemory mem{};
  unsigned int temp_c = 0;
  unsigned int fan_pct = 0;
  unsigned int gr_clock_mhz = 0;
  unsigned int mem_clock_mhz = 0;

  bool ok_util = nvml_.nvmlDeviceGetUtilizationRates &&
                 (nvml_.nvmlDeviceGetUtilizationRates(nvml_device_, &util) == NVML_SUCCESS);
  bool ok_mem = nvml_.nvmlDeviceGetMemoryInfo &&
                (nvml_.nvmlDeviceGetMemoryInfo(nvml_device_, &mem) == NVML_SUCCESS);
  bool ok_temp =
      nvml_.nvmlDeviceGetTemperature &&
      (nvml_.nvmlDeviceGetTemperature(nvml_device_, NVML_TEMPERATURE_GPU, &temp_c) == NVML_SUCCESS);
  bool ok_fan = nvml_.nvmlDeviceGetFanSpeed &&
                (nvml_.nvmlDeviceGetFanSpeed(nvml_device_, &fan_pct) == NVML_SUCCESS);
  bool ok_gr_clk = nvml_.nvmlDeviceGetClockInfo &&
                   (nvml_.nvmlDeviceGetClockInfo(nvml_device_, NVML_CLOCK_GRAPHICS,
                                                 &gr_clock_mhz) == NVML_SUCCESS);
  bool ok_mem_clk =
      nvml_.nvmlDeviceGetClockInfo &&
      (nvml_.nvmlDeviceGetClockInfo(nvml_device_, NVML_CLOCK_MEM, &mem_clock_mhz) == NVML_SUCCESS);

  float watts = 0.0f;
  bool explicit_zero = false;
  bool ok_pwr = resolve_power_w(watts, explicit_zero);

  out_data.gpu_available = true;
  std::snprintf(out_data.gpu_vendor, sizeof(out_data.gpu_vendor), "NVIDIA");
  if (gpu_name_[0] != '\0') {
    std::snprintf(out_data.gpu_name, sizeof(out_data.gpu_name), "%s", gpu_name_);
  }
  if (gpu_driver_version_[0] != '\0') {
    std::snprintf(out_data.gpu_driver_version, sizeof(out_data.gpu_driver_version), "%s",
                  gpu_driver_version_);
  }

  if (ok_util) {
    out_data.gpu_load_pct = static_cast<float>(util.gpu);
  }
  if (ok_gr_clk) {
    out_data.gpu_clock_mhz = static_cast<int>(gr_clock_mhz);
  }
  if (ok_mem) {
    out_data.gpu_vram_used_gb = static_cast<float>(mem.used) / (1024.0f * 1024.0f * 1024.0f);
    out_data.gpu_vram_total_gb = static_cast<float>(mem.total) / (1024.0f * 1024.0f * 1024.0f);
  }
  if (ok_mem_clk) {
    out_data.gpu_vram_clock_mhz = static_cast<int>(mem_clock_mhz);
    float max_bw_gbs = (static_cast<float>(mem_clock_mhz) * 2.0f *
                        (static_cast<float>(gpu_bus_width_bits_) / 8.0f)) /
                       1000.0f;
    float used_vram_bw = max_bw_gbs * (ok_util ? (static_cast<float>(util.memory) / 100.0f) : 0.0f);
    out_data.gpu_bandwidth_gbs = used_vram_bw;
  }
  if (ok_temp) {
    out_data.gpu_temp_c = static_cast<int>(temp_c);
  }
  if (ok_fan) {
    out_data.gpu_fan_pct = static_cast<int>(fan_pct);
  }
  if (ok_pwr) {
    out_data.gpu_power_w = watts;
  } else if (explicit_zero) {
    out_data.gpu_power_w = 0.0f;
  }
}

void NvidiaGpuProvider::shutdown() noexcept {
  if (nvml_initialized_ && nvml_.nvmlShutdown) {
    nvml_.nvmlShutdown();
  }
  nvml_initialized_ = false;
  if (nvml_lib_) {
    dlclose(nvml_lib_);
    nvml_lib_ = nullptr;
  }
  nvml_device_ = nullptr;
  nvml_ = {};
  prev_energy_mj_ = 0;
  prev_energy_time_ = {};
  active_power_source_.store("unavailable", std::memory_order_relaxed);
  logged_dlopen_fail_ = false;
  logged_init_fail_ = false;
  logged_power_fail_ = false;
  logged_power_fallback_ = false;
}

}  // namespace dolphin_hud
