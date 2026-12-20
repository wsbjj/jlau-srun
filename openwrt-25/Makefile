#
# luci-app-jlau-srun —— 吉林农业大学校园网（深澜 SRun）自动登录
#
# OpenWrt 25.12 用 apk 包管理；本文件供 OpenWrt SDK / 源码树编译使用。
# 手工打包见 scripts/build-apk.sh。
#
# 用法：
#   cp -r openwrt-25 <openwrt>/package/jlau-srun
#   cd <openwrt> && make menuconfig     # LuCI → Applications → luci-app-jlau-srun
#   make package/luci-app-jlau-srun/compile V=s
#

include $(TOPDIR)/rules.mk

PKG_NAME:=luci-app-jlau-srun
PKG_VERSION:=1.0.0
PKG_RELEASE:=1
PKG_LICENSE:=MIT
PKG_MAINTAINER:=jlau-srun contributors

LUCI_TITLE:=吉林农业大学校园网（深澜 SRun）自动登录
LUCI_DESCRIPTION:=断网自动重连的深澜 SRun 认证客户端。纯 ucode 实现，无 Lua/luasocket 依赖。
LUCI_DEPENDS:=+ucode +ucode-mod-fs +ucode-mod-math +ucode-mod-uci +ucode-mod-log +luci-base +curl
LUCI_PKGARCH:=all

include $(TOPDIR)/feeds/luci/luci.mk

define Package/$(PKG_NAME)/conffiles
/etc/config/jlau-srun
endef

# root/ 与 htdocs/ 已是标准布局，luci.mk 会按规则安装；
# 这里只补一条：把 htdocs 装到 /www。
define Package/$(PKG_NAME)/install
	$(INSTALL_DIR) $(1)/etc/config $(1)/etc/init.d
	$(INSTALL_CONF) ./root/etc/config/jlau-srun $(1)/etc/config/
	$(INSTALL_BIN) ./root/etc/init.d/jlau-srun $(1)/etc/init.d/

	$(INSTALL_DIR) $(1)/usr/bin $(1)/usr/libexec/jlau-srun
	$(INSTALL_BIN) ./root/usr/bin/jlau-srun $(1)/usr/bin/
	$(INSTALL_DATA) ./root/usr/libexec/jlau-srun/*.uc $(1)/usr/libexec/jlau-srun/

	$(INSTALL_DIR) $(1)/usr/share/rpcd/ucode $(1)/usr/share/rpcd/acl.d $(1)/usr/share/luci/menu.d
	$(INSTALL_DATA) ./root/usr/share/rpcd/ucode/jlau-srun.uc $(1)/usr/share/rpcd/ucode/
	$(INSTALL_DATA) ./root/usr/share/rpcd/acl.d/luci-app-jlau-srun.json $(1)/usr/share/rpcd/acl.d/
	$(INSTALL_DATA) ./root/usr/share/luci/menu.d/luci-app-jlau-srun.json $(1)/usr/share/luci/menu.d/

	$(INSTALL_DIR) $(1)/www/luci-static/resources/view/jlau-srun
	$(INSTALL_DATA) ./htdocs/luci-static/resources/view/jlau-srun/main.js \
		$(1)/www/luci-static/resources/view/jlau-srun/
endef

define Package/$(PKG_NAME)/postinst
#!/bin/sh
[ -n "$${IPKG_INSTROOT}" ] || {
	/etc/init.d/jlau-srun enable >/dev/null 2>&1
	/etc/init.d/jlau-srun restart >/dev/null 2>&1
}
exit 0
endef

$(eval $(call BuildPackage,$(PKG_NAME)))
