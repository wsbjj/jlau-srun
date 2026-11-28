// 构建期辅助：让 macOS 上的 `apk mkpkg` 把本地 uid/gid 写成 root
//
// 背景：OpenWrt 的 apk 包用字符串用户名记录文件属主。apk-tools 在非 Linux
// 平台走 getpwent()/getgrent()（macOS 没有 fgetpwent_r），于是 macOS 构建机
// 会把 "bujunjie:staff" 写进包里，装到路由器上文件就归 nobody。
//
// macOS 的 dyld 是 two-level namespace，单纯 DYLD_INSERT_LIBRARIES 覆盖符号
// 不会生效（连 DYLD_FORCE_FLAT_NAMESPACE 也不够），必须用 __interpose 段。
//
// 只在 scripts/build-apk.sh 里用，不随插件发布。

#define _GNU_SOURCE
#include <pwd.h>
#include <grp.h>
#include <string.h>
#include <unistd.h>

static struct passwd pw;
static struct group gr;
static int pw_done, gr_done;

static struct passwd *fake_getpwent(void)
{
	if (pw_done)
		return NULL;
	pw_done = 1;

	memset(&pw, 0, sizeof(pw));
	pw.pw_name = "root";
	pw.pw_passwd = "x";
	pw.pw_uid = getuid();
	pw.pw_gid = getgid();
	pw.pw_gecos = "root";
	pw.pw_dir = "/root";
	pw.pw_shell = "/bin/sh";
	return &pw;
}

static struct group *fake_getgrent(void)
{
	if (gr_done)
		return NULL;
	gr_done = 1;

	memset(&gr, 0, sizeof(gr));
	gr.gr_name = "root";
	gr.gr_passwd = "x";
	gr.gr_gid = getgid();
	gr.gr_mem = NULL;
	return &gr;
}

static void fake_endpwent(void) { pw_done = 0; }
static void fake_setpwent(void) { pw_done = 0; }
static void fake_endgrent(void) { gr_done = 0; }
static void fake_setgrent(void) { gr_done = 0; }

#define DYLD_INTERPOSE(_repl, _orig) \
	__attribute__((used)) static struct { const void *r; const void *o; } \
	_dyld_interpose_##_orig __attribute__((section("__DATA,__interpose"))) = \
	{ (const void *)&_repl, (const void *)&_orig }

DYLD_INTERPOSE(fake_getpwent, getpwent);
DYLD_INTERPOSE(fake_endpwent, endpwent);
DYLD_INTERPOSE(fake_setpwent, setpwent);
DYLD_INTERPOSE(fake_getgrent, getgrent);
DYLD_INTERPOSE(fake_endgrent, endgrent);
DYLD_INTERPOSE(fake_setgrent, setgrent);
