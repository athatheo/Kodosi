FROM --platform=$BUILDPLATFORM mcr.microsoft.com/dotnet/sdk:11.0.100@sha256:2794448a07118a6eaf00f29ab5d2bf44928517ce5ff86505a63a69230374f599 AS build
WORKDIR /source
COPY --link backend/Directory.Build.props backend/Directory.Packages.props backend/NuGet.Config backend/
COPY --link backend/src/Kodosi.Host/Kodosi.Host.csproj backend/src/Kodosi.Host/packages.lock.json backend/src/Kodosi.Host/
RUN dotnet restore backend/src/Kodosi.Host/Kodosi.Host.csproj --locked-mode
COPY --link backend/ backend/
RUN dotnet publish backend/src/Kodosi.Host/Kodosi.Host.csproj --configuration Release --no-restore --output /app/publish /p:UseAppHost=false

FROM mcr.microsoft.com/dotnet/aspnet:11.0.0@sha256:ca396ece3f2a2e62c7a03f1d7d710b8bc7e8c9dea5597d091178d9f5bfca13f0 AS runtime
WORKDIR /app
RUN apt-get update && apt-get install -y --no-install-recommends curl && rm -rf /var/lib/apt/lists/*
COPY --link --from=build /app/publish/ ./
USER $APP_UID
EXPOSE 8080 3478/udp
ENTRYPOINT ["dotnet", "Kodosi.Host.dll"]
