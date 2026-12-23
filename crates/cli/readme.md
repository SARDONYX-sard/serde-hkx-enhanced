# CLI

## Examples

```shell
# - hkx -> xml
./hkxc convert --input ./defaultmale.hkx --format xml

# - xml -> hkx(32bit)
./hkxc convert -i ./defaultmale.xml -o ./defaultmale.hkx --format win32
# - xml -> hkx(64bit)
./hkxc convert -i ./defaultmale.xml -v amd64

# - hkx(32bit) -> hkx(64bit)
./hkxc convert -i ./defaultmale_x86.hkx -o ./defaultmale_x64.hkx -v amd64
# - hkx(64bit) -> hkx(32bit)
./hkxc convert -i ./defaultmale_x64.hkx -o ./defaultmale_x86.hkx -v win32
```
