%global app_id dev.g3code.Desktop
%global debug_package %{nil}

Name:           g3code
Version:        %{app_version}
Release:        1
Summary:        Native coding workspace and server
License:        LicenseRef-MITNC-1.0 AND MIT
URL:            https://github.com/gregor-tokarev/g3code
Requires:       libvulkan.so.1()(64bit)
Requires:       libgtk-3.so.0()(64bit)
Requires:       desktop-file-utils
Recommends:     mesa-vulkan-drivers

%description
Manage coding projects and conversations with G3 Code and its local server.

%install
cp -a %{staged_root}/. %{buildroot}/

%post
update-desktop-database -q /usr/share/applications || :

%postun
update-desktop-database -q /usr/share/applications || :

%files
/usr/bin/g3code
/usr/bin/g3-server
/usr/lib/g3code
/usr/share/applications/%{app_id}.desktop
/usr/share/icons/hicolor/512x512/apps/%{app_id}.png
/usr/share/metainfo/%{app_id}.metainfo.xml
/usr/share/g3code
%license /usr/share/licenses/g3code/LICENSE
