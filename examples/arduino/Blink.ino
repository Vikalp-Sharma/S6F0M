// Simple Arduino sketch used to test the sketch converter.
// Convert: s6f0m convert examples/arduino/Blink.ino -o examples/generated/Blink.s6
void setup() {
  pinMode(LED_BUILTIN, OUTPUT);
}

void loop() {
  digitalWrite(LED_BUILTIN, HIGH);
  delay(200);
  digitalWrite(LED_BUILTIN, LOW);
  delay(800);
}
