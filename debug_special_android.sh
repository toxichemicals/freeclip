sudo logcat -c
sudo am start -n dev.freeclip.recorder/.MainActivity
sleep 3
sudo logcat -d > ~/freeclip-crash.txt

PID=$(grep -E "Start proc .*dev\.freeclip\.recorder" ~/freeclip-crash.txt | tail -n 1 | sed -E 's/.*Start proc ([0-9]+):dev\.freeclip\.recorder.*/\1/')
echo "PID: ${PID:-not found}"

grep -E "dev\.freeclip\.recorder|AndroidRuntime|DEBUG|nativeloader|libc" ~/freeclip-crash.txt | grep -E "FATAL|UnsatisfiedLink|dlopen|abort|signal|${PID:-NO_PID}" | tail -n 80

