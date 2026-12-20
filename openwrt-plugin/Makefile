# OpenWrt 包定义：luci-app-jlau-srun
#
# 用法（SDK 或源码树）：
#   cp -r openwrt-plugin <openwrt>/package/jlau-srun
#   cd <openwrt> && make menuconfig     # LuCI → Applications → luci-app-jlau-srun
#   make package/luci-app-jlau-srun/compile V=s
#   make package/luci-app-jlau-srun/install

include $(TOPDIR)/rules.mk

PKG_NAME:=luci-app-jlau-srun
PKG_VERSION:=1.0.0
PKG_RELEASE:=1
PKG_LICENSE:=MIT
PKG_MAINTAINER:=jlau-srun contributors

LUCI_TITLE:=吉林农业大学校园网（深澜 SRun）自动登录
LUCI_DEPENDS:=+lua +luci-base +uclient-fetch +curl
LUCI_PKGARCH:=all
LUCI_DESCRIPTION:=断网自动重连的深澜 SRun 认证客户端，纯 Lua 实现，适配 MT7621 等低配路由器。

include $(TOPDIR)/feeds/luci/luci.mk

# 本仓库的 files/ 已是标准 OpenWrt 目录结构，无需额外安装规则。
define Package/$(PKG_NAME)/conffiles
/etc/config/jlau-srun
endef

$(eval $(call BuildPackage,$(PKG_NAME)))
