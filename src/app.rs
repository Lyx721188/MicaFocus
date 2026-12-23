//! STA entry point and WinRT composition for the WinUI 3 Application.
use naui_winui3::{
    ApartmentType, ChildClass, Compose, CreateInstanceFn,
    Microsoft::UI::Xaml::{
        Application, ApplicationInitializationCallback,
        Controls::XamlControlsResources,
        IApplicationFactory, IApplicationOverrides, IApplicationOverrides_Impl,
        LaunchActivatedEventArgs,
        Markup::{IXamlMetadataProvider, IXamlMetadataProvider_Impl, IXamlType, XmlnsDefinition},
        ResourceDictionary,
        XamlTypeInfo::XamlControlsXamlMetaDataProvider,
    },
    Windows::UI::Xaml::Interop::TypeName,
    init_apartment,
};
use std::cell::RefCell;
use windows_core::{Array, Error, HSTRING, IInspectable_Vtbl, Interface, Ref, Result, implement};

thread_local! {
    static APP: RefCell<Option<Application>> = const { RefCell::new(None) };
    static FAILURE: RefCell<Option<Error>> = const { RefCell::new(None) };
}

#[implement(IApplicationOverrides, IXamlMetadataProvider)]
struct FocusApplication {
    metadata: XamlControlsXamlMetaDataProvider,
    test: bool,
}

impl ChildClass for FocusApplication {
    type BaseType = Application;
    type FactoryInterface = IApplicationFactory;

    fn create_interface_fn(v: &<IApplicationFactory as Interface>::Vtable) -> CreateInstanceFn {
        v.CreateInstance
    }
    fn identity_vtable(outer: &mut Self::Outer) -> &mut &'static IInspectable_Vtbl {
        &mut outer.identity
    }
    fn ref_count(outer: &Self::Outer) -> &windows_core::imp::WeakRefCount {
        &outer.count
    }
    fn into_outer(self) -> Self::Outer {
        FocusApplication::into_outer(self)
    }
}

impl IXamlMetadataProvider_Impl for FocusApplication_Impl {
    fn GetXamlType(&self, name: &TypeName) -> Result<IXamlType> {
        self.metadata.GetXamlType(name)
    }
    fn GetXamlTypeByFullName(&self, name: &HSTRING) -> Result<IXamlType> {
        self.metadata.GetXamlTypeByFullName(name)
    }
    fn GetXmlnsDefinitions(&self) -> Result<Array<XmlnsDefinition>> {
        self.metadata.GetXmlnsDefinitions()
    }
}

impl IApplicationOverrides_Impl for FocusApplication_Impl {
    fn OnLaunched(&self, _: Ref<'_, LaunchActivatedEventArgs>) -> Result<()> {
        let launch = || -> Result<()> {
            let resources = XamlControlsResources::new()?.cast::<ResourceDictionary>()?;
            Application::Current()?
                .Resources()?
                .MergedDictionaries()?
                .Append(&resources)?;
            crate::ui::launch(self.test)
        };
        if let Err(error) = launch() {
            fail(error);
        }
        Ok(())
    }
}

pub fn fail(error: Error) {
    eprintln!("WinUI: {error:?}");
    FAILURE.with(|f| f.replace(Some(error)));
    if let Ok(app) = Application::Current() {
        let _ = app.Exit();
    }
}

pub fn run(test: bool) -> Result<()> {
    #[cfg(feature = "portable")]
    let _runtime = naui_winui3::self_contained::SelfContained::activate()?.ok_or_else(|| {
        Error::new(
            windows_core::HRESULT(0x80070002u32 as i32),
            "缺少随附的 Windows App SDK 文件",
        )
    })?;
    #[cfg(not(feature = "portable"))]
    let _runtime = {
        use naui_winui3::bootstrap::{PackageDependency, Version};
        Version::ALL
            .iter()
            .find_map(|&v| PackageDependency::initialize(v).ok())
            .ok_or_else(|| {
                Error::new(
                    windows_core::HRESULT(0x80040154u32 as i32),
                    "未找到 Windows App Runtime",
                )
            })?
    };
    init_apartment(ApartmentType::SingleThreaded)?;
    Application::Start(&ApplicationInitializationCallback::new(move |_| {
        XamlControlsXamlMetaDataProvider::Initialize()?;
        let metadata = XamlControlsXamlMetaDataProvider::new()?;
        let app = Compose::compose(FocusApplication { metadata, test })?;
        APP.with(|a| a.replace(Some(app)));
        Ok(())
    }))?;
    crate::ui::cleanup();
    APP.with(|a| a.take());
    FAILURE.with(|f| f.take()).map_or(Ok(()), Err)
}
