#include "Thermo.h"

// MCP9808-compatible temperature sensor at 7-bit address 0x18.
// Ambient register 0x05/0x06 holds a signed 13-bit value in 1/16 degree C steps.
#define THERMO_ADDR 0x18
#define THERMO_CONFIG 0x01
#define THERMO_AMBIENT 0x05

Thermo::Thermo() {
  // Nothing to do.
}

void Thermo::begin() {
  Wire.begin();
  Wire.beginTransmission(THERMO_ADDR);
  Wire.write(THERMO_CONFIG);
  Wire.write(0x60);
  Wire.endTransmission();
}

float Thermo::readTempC() {
  Wire.beginTransmission(THERMO_ADDR);
  Wire.write(THERMO_AMBIENT);
  Wire.endTransmission();
  Wire.requestFrom(THERMO_ADDR, 2);
  uint8_t hi = Wire.read();
  uint8_t lo = Wire.read();
  int raw = (hi & 0x1F) * 256 + lo;
  if (hi & 0x10) {
    raw = raw - 0x2000;
  }
  return raw * 0.0625;
}
