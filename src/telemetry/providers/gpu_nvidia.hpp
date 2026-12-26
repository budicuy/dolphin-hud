#pragma once

#include <atomic>
#include <chrono>
#include <cstdint>
#include <string>

namespace dolphin_hud {

namespace nvml_const {
constexpr int kSuccess = 0;
constexpr unsigned int kFieldDevPowerAverage = 185u;
constexpr unsigned int kFieldDevPowerInstant = 186u;
constexpr unsigned int kPowerScopeGpu = 0u;
constexpr int kValueTypeDouble = 0;
constexpr int kValueTypeUnsignedInt = 1;
constexpr int kValueTypeUnsignedLongLong = 3;
constexpr float kMaxReasonablePowerW = 1500.0f;
}  // namespace nvml_const

union NvmlValue {
  double dVal;
  unsigned int uiVal;
  unsigned long ulVal;
  unsigned long long ullVal;
  signed long long sllVal;
  signed int siVal;
};

struct NvmlFieldValue {
  unsigned int fieldId = 0;
  unsigned int scopeId = 0;
  long long timestamp = 0;
  long long latencyUsec = 0;
  int valueType = 0;
  int nvmlReturn = 0;
  NvmlValue value{};
};
static_assert(sizeof(NvmlFieldValue) == 40, "NvmlFieldValue must match nvmlFieldValue_t ABI");

struct NvmlDispatch {
  int (*nvmlInit_v2)() = nullptr;
  int (*nvmlShutdown)() = nullptr;
  int (*nvmlSystemGetDriverVersion)(char*, unsigned int) = nullptr;
  int (*nvmlDeviceGetCount_v2)(unsigned int*) = nullptr;
  int (*nvmlDeviceGetHandleByIndex_v2)(unsigned int, void**) = nullptr;
  int (*nvmlDeviceGetName)(void*, char*, unsigned int) = nullptr;
  int (*nvmlDeviceGetUtilizationRates)(void*, void*) = nullptr;
  int (*nvmlDeviceGetMemoryInfo)(void*, void*) = nullptr;
  int (*nvmlDeviceGetTemperature)(void*, int, unsigned int*) = nullptr;
  int (*nvmlDeviceGetFanSpeed)(void*, unsigned int*) = nullptr;
  int (*nvmlDeviceGetPowerUsage)(void*, unsigned int*) = nullptr;
  int (*nvmlDeviceGetFieldValues)(void*, int, NvmlFieldValue*) = nullptr;
  int (*nvmlDeviceGetTotalEnergyConsumption)(void*, unsigned long long*) = nullptr;
  int (*nvmlDeviceGetClockInfo)(void*, int, unsigned int*) = nullptr;
  int (*nvmlDeviceGetMemoryBusWidth)(void*, unsigned int*) = nullptr;
  int (*nvmlDeviceGetPciInfo)(void*, void*) = nullptr;
};

struct TelemetryData;
using HardwareTelemetryData = TelemetryData;

class NvidiaGpuProvider {
public:
  NvidiaGpuProvider();
  ~NvidiaGpuProvider();

  NvidiaGpuProvider(const NvidiaGpuProvider&) = delete;
  NvidiaGpuProvider& operator=(const NvidiaGpuProvider&) = delete;

  bool init(const std::string& root_prefix, uint32_t vendor_id, uint32_t device_id,
            const NvmlDispatch* mock_dispatch = nullptr);
  void poll(HardwareTelemetryData& out_data);
  void shutdown() noexcept;

  void set_root_prefix(const std::string& prefix) noexcept { root_prefix_ = prefix; }
  [[nodiscard]] bool is_d3cold_suspended() const noexcept;
  [[nodiscard]] const char* active_power_source() const noexcept {
    return active_power_source_.load(std::memory_order_relaxed);
  }

private:
  bool resolve_power_w(float& out_watts, bool& out_explicit_zero) noexcept;

  std::string root_prefix_;
  void* nvml_lib_ = nullptr;
  void* nvml_device_ = nullptr;
  bool nvml_initialized_ = false;
  unsigned int gpu_bus_width_bits_ = 192;
  char gpu_name_[48] = "NVIDIA GPU";
  char gpu_driver_version_[32] = "N/A";

  NvmlDispatch nvml_{};
  uint64_t prev_energy_mj_ = 0;
  std::chrono::steady_clock::time_point prev_energy_time_{};
  std::atomic<const char*> active_power_source_{"unavailable"};

  bool logged_dlopen_fail_ = false;
  bool logged_init_fail_ = false;
  bool logged_power_fail_ = false;
  bool logged_power_fallback_ = false;
};

}  // namespace dolphin_hud
