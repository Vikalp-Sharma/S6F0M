#ifndef THERMO_H
#define THERMO_H
#include <Arduino.h>
#include <Wire.h>

class Thermo {
 public:
  Thermo();
  void begin();
  float readTempC();
};
#endif
